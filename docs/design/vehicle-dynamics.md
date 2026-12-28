# Vehicle dynamics: suspension, tyres, drivetrain and soft ground

Status: **steps 1 to 5 are built** (step 4, soft ground, 2026-12-07; step 5, the game,
2026-12-08) **and step 8, the steering's own state and the handbrake turn (2026-12-09)**, and
*the parking brake* (2026-12-22), which holds only while its tyres can (2026-12-22); **tracks
are built, step 1 on firm ground (2026-12-22)**; each step's *As built* says what is there and
what differs from the design. A vehicle rides our own
wheel model since step 1 (*Step 1*, *As built*): springs and dampers with real numbers stepped 8
times in a tick, tyres that hold air and take their force from slip (step 2), a body that holds
still at rest. Before step 1 a vehicle rode Rapier's ray-cast controller with the suspension
capped at a stiffness of 2000 and a damping of 100 because the impulse scheme rang above them.
This document
is the plan to make a vehicle drive like the real thing: springs and dampers with real numbers, tyres
that hold air and take a landing, grip that comes from slip, a drivetrain with gears and
differentials, and ground that gives way under a heavy wheel. It is one level: the body stays
rigid. A body that deforms (a mesh of masses and beams) is a later, separate question
(*Later*, and `soft-body-vehicles.md`).

All of it is clean room (AGENTS.md rule 14): built from the public vehicle-dynamics literature
(tyre and vehicle dynamics after Pacejka; race-car vehicle dynamics after Milliken and Milliken;
fundamentals of vehicle dynamics after Gillespie; terramechanics after Bekker and Wong) and from
our own measurements, never from another engine's code, files or numbers.

## Principles

- **Our own wheel model, the body still Rapier's.** The chassis stays a Rapier body behind the
  adapter (`physics.md`). The wheels, the suspension, the tyres and the drivetrain become our own
  code in `gamecraft-sim` (a `vehicle_dynamics` module), which hands Rapier one force and one
  torque per tick at the chassis' centre of mass, or a force at each contact point. Rapier's
  ray-cast vehicle controller, its `WheelTuning`, the gravity kick of the old adapter and the
  caps of 2000 and 100 were retired with step 1 (2026-12-04), once the new model passed every
  old oracle.
- **A faster step for the wheels, with the chassis inside it.** The wheels run their own fixed
  substep inside the tick: `wheel_substeps` per tick, data of the vehicle with a named default
  (8, so 480 Hz at the engine's 60 Hz; a rate must divide the tick) and a range (1 to 32). A
  private copy of the chassis' rigid-body state is integrated together with the wheels in every
  substep (dampers, stops and rims linearly implicit, the suspension and tyre springs
  symplectic); holding the chassis still over the substeps is unstable against the tyre and stop
  stiffnesses. After the last substep the mean force and torque go to Rapier, held over its step,
  and the copy is thrown away. A stability bound per wheel and per corner, checked at the command
  surface, replaces the caps of 2000 and 100. The scheme, its bounds and the contact geometry are
  written out in `vehicle-dynamics-research.md`, *For step 1*. Deterministic: fixed counts, `f64`, the
  maths through `gamecraft_math::Portable`, every vehicle stepped in id order.
- **The research behind it** is `vehicle-dynamics-research.md` (methods, formulas, typical values
  marked published, derived or estimated, stability, pitfalls, sources). Where the two differ,
  this document decides.
- **Everything is data of the `vehicle` component**, with units in the names and SI values:
  a pack describes a jeep, a lorry or a buggy by numbers, and the engine has no kind of vehicle
  in it (AGENTS.md rule 16). Every field has a named default chosen so that a vehicle of today's
  file drives as close to today as the new model allows; a world that sets none of the new
  fields keeps its file text.
- **Hashes.** A world without a vehicle keeps every hash. A world with one moves its hashes when
  the model changes; the change is pinned anew in the same commit and said in its message and in
  `decisions.md`, once per step.
- **Nothing hidden.** `sim.state` lists per wheel what a driver would feel and an engineer would
  log: the spring's travel and force, the tyre's deflection and pressure, the slip ratio and
  slip angle, the forces at the contact, the wheel's speed, the sinkage; per vehicle the engine
  speed, the gear, the clutch, the differentials' state.

## Step 1: suspension, and tyres that hold air

- **A wheel is a cylinder, not a ray.** The contact is found with a shape cast of the wheel's
  cylinder (or a few rays across its width) along the strut's axis, so a wheel rides over a
  kerb, a log or a rock edge instead of dropping into a crack.
- **The spring and the damper.** Per wheel: `spring_n_per_m`, the rest length (today's
  `suspension_m`) and `travel_m` (the compression and the extension limit; the rest length when
  left out), `bump_n_s_per_m` and `rebound_n_s_per_m` (separate damping each way, as real dampers
  have), and a bump stop: a stiff progressive spring over the last `bump_stop_m` of travel, so a
  hard landing ends on rubber, not in a numerical explosion. An anti-roll bar couples two wheels'
  travel: on the vehicle, `anti_roll: [{wheels: [i, j], n_per_m}]`, newtons per metre of
  difference between the two springs' compression.
- **The tyre is a second spring, of air.** Per wheel: `tyre_pressure_kpa` (data, and a command
  can change it while playing: a puncture, a driver who lets air out for sand) and the tyre's
  section (`tyre_width_m`, `tyre_sidewall_m`). The tyre's radial stiffness follows from its
  pressure and its contact patch (a closed-form model of the pneumatic tyre: the load is the
  pressure over the patch plus a carcass term), so a soft tyre deflects more, grows its patch
  and smooths a bump, and a hard one bounces. The tyre's own damping is small and data. Under a
  big landing the tyre deflects to its sidewall height and the load goes to the rim (a stiff
  stop, and a counter of rim strikes, which a pack may turn into damage). The suspension spring
  and the tyre spring act in series: the wheel's unsprung mass (`wheel_mass_kg`) sits between
  them, which gives the two natural frequencies a real car has (the body around 1 to 2 Hz, the
  wheel hop around 10 to 15 Hz).
- **Oracles.**
  - On a symmetric vehicle: the spring's static sag is `m_s g / k_w` and the tyre's deflection
    `(m_s + m_u) g / k_t`, each to a millimetre.
  - The body's bounce and the wheel hop have the two frequencies of the quarter car with the
    spring and the tyre in series (not `sqrt(k / m)` of the spring alone, which is about 5 %
    high), within 2 %, and the bounce decays as the damping ratio says, within 10 %.
  - The tyre's deflection under a static load matches the pressure model, and the ratio of the
    stiffnesses at a pressure and at half of it is the model's ratio (about 1.74 for a car tyre,
    not 2), within 2 %.
  - At rest a vehicle's state stops changing: no limit cycle of the stops or of the one-sided
    tyre contact.
  - A drop from 1 m onto flat ground: the peak load on a wheel is bounded by the spring, the
    bump stop and the tyre in series (an energy balance), no number is non-finite, and the body
    comes to rest within two seconds. The same drop with the tyres at a quarter of their
    pressure strikes the rims and says so, if the default vehicle's numbers give a strike
    (computed before the oracle is pinned).
- **Decisions for step 1 (2026-12-05).** Step 1 has no slip curve: the new module carries
  today's drive, brake and side forces in their present form until step 2 replaces them, so the
  old oracles of `physics.md` still pass. A file that sets none of the tyre fields gets no tyre
  spring and no wheel mass (the wheel follows the ground and the strut is the only spring), so
  today's closed forms hold and its text is kept; today's `stiffness` and `damping` map onto the
  spring and the two damping rates (`vehicle-dynamics-research.md`, *Today's fields*).
  - A single bump at speed: the body's peak acceleration is lower with soft tyres than with
    hard ones.

**As built (2026-12-04).** What step 1 is in the engine:

- **The module.** `gamecraft-sim`'s `vehicle_dynamics`: no library type in it. It resolves a
  vehicle's data with the body's mass (`VehicleModel::resolve`), checks that its springs and
  dampers can be stepped at the tick over `wheel_substeps` (`check`), and steps the wheels with a
  copy of the chassis `wheel_substeps` times over the tick (`step`), dampers, stops and rims
  linearly implicit, the springs symplectic. It hands back the mean force and torque, what each
  wheel did, and where the copy ended. The adapter (`physics.rs`) casts each wheel once a tick
  after the library steps the body: the hit is a plane for the whole tick. Without tyre fields a
  wheel is a ray of its rest length and its radius, as before, and its sag is read from the
  ground each tick; with them it is a cylinder of the tyre's width, and its contact is the
  cast's normal and witness point, except for a tyre that already rests on the ground: its
  tread then meets several triangles of it at once, and its cast answers with the normal of an
  edge between two, so the wheel reads the face under its centre instead, by a ray down the
  strut (2026-12-21). Until then a tyre squashed by a third of its radius read flat ground
  tilted by up to 16 degrees, lost and regained its load at every seam of the ground, and a
  laden dumper stopped on a loose ramp it has the pull to climb. The cast's normal stands
  where the two lie more than 30 degrees apart (an edge or a wall the centre is not over) and
  where they lie within half a degree: the cast read that face, and keeps it to the bit.
- **Today's fields, mapped.** A spring left out is `stiffness x` the body's mass (today's 30 per
  kilogram: 36 000 N/m for 1200 kg), a damper left out is `damping x` the body's mass each way
  (today's 5: 6000 N·s/m), the travel is the rest length, the bump stop 5 cm, a wheel 35 kg, a
  tyre 220 kPa, 0.205 m wide, a 0.123 m sidewall, 200 N·s/m of its own damping. The caps of 2000
  and 100 are 10 000 and 500, and the strut's own numbers go to 1e8 N/m and 1e6 N·s/m: what
  bounds them is the fence below, not a cap. The tyre's stiffness is `2.75 p sqrt(W D) + 33.8
  kN/m` with the tread `W = (1.03 - 0.004 AR) x` the section width and the diameter `D`: 237.8
  kN/m for the default tyre, 135.7 kN/m at half its pressure (a ratio of 1.75), 84.8 kN/m at a
  quarter (2.80). The rim's stop is twenty times the tyre's stiffness beyond the sidewall.
- **The fence.** A wheel whose spring, its bar, its bump stop or its tyre is too stiff for its
  own mass, or for the body's corner behind it, at the vehicle's `wheel_substeps`, is refused by
  name: "wheels[0].spring_n_per_m: the spring is 12000000 newtons per metre, and it would ring on
  a corner of 300 kg at 8 substeps: give at most 2742.9 for each kilogram of the body, or
  wheel_substeps 16 or more". The advice is the least substeps that satisfies every bound of the
  wheel, or the least mass. While playing the refusal is a problem sentence in `problems` and
  the body goes on without its wheels until the vehicle is set right, never a crash.
- **The landing.** The library's body and the copy are stepped under the same mean force; where
  they part (bounded: 1 cm and 0.01 rad) the difference is lent to the body as an impulse for
  that one step and taken off after, so a landing ends where the wheels say and nothing else sees
  it.
- **A change while playing.** Any edit while playing makes the body again at rest where it
  stands. How far each wheel's spring has compressed, how fast, its rim strikes and how far it
  rolled wait for the vehicle made on the new body when it has as many wheels, so a tyre's
  `tyre_pressure_kpa` changes while the car is driven without a jolt (the default car's spring
  keeps its 82 mm within two; a reset travel would slam it 60 mm at 1.6 m/s).
- **At rest, still.** What the wheels give never cancels gravity to the last bit, so a body
  stepped forever crept at under a nanometre a second and its state never held still. A vehicle
  that stands on all its wheels and is still before the step, after it and after what the step
  gave it (under a micrometre a second, 1e-5 rad/s: `REST_SPEED_MPS`) is put back where the step
  found it, to the bit, awake as ever. A push, a touch, the engine and the brakes are thousands
  of times over those bounds and pass untouched.
- **The oracles, measured** (`gamecraft-sim`'s `suspension` tests, the engine's `vehicles`
  tests, the `vehicle-suspension-drop` scene of `gamecraft-wasmcheck`): the sag 81.75 mm, a
  millimetre from `m g / k`, and the tyre's 13.8 mm from `(m_s + m_u) g / k_t`; the body's bounce
  at 1.62 Hz and the wheel hop at 14.1 Hz, the quarter car's two frequencies within 2 %; the
  bounce with no damping keeps its swing over a thousand periods, and with the default dampers
  shrinks by 3.7e-4 a period (the quartic's slowest root: the default quarter car is
  overdamped, and the one-mass estimate of the research is six times off, see the correction
  there); the squash 1.78 times at half the pressure (the model says 1.75) and 2.8 times at a
  quarter; a metre's drop finite, at rest within two seconds, onto the rim at a quarter of the
  pressure and not at the default; a strip 5 cm high at 8 m/s shakes the body at 12.6 m/s^2 on
  tyres at 220 kPa and 16.7 at 440; the physics' state of a settled car bit-identical 600 ticks
  on; a bar softens one wheel's step and hardens the other's; the hashes of 45 scenarios equal
  natively and in wasm.
- **The pitch under braking, as measured (2026-12-09).** The springs' closed form is
  `F h / (k L^2)`: the tyres' force acts at the ground, `h` the centre of mass above it, `L`
  the wheelbase, `k` a spring, which with the stiffness per kilogram is `a h / (30 L^2)`.
  The test car of `gamecraft-sim`'s `centre_of_mass` tests (1200 kg on tyre-less wheels
  2.6 m apart, braking with 6000 N from 10 m/s) is read while it still has half its speed,
  where the stop is at its steady state: its nose is 1.19, 0.98, 0.77 and 0.49 degrees down
  with its centre 0.868, 0.718, 0.568 and 0.368 m up, 0.95 to 0.97 of the closed form, and
  the springs' moment about the centre of mass answers the tyres' to within 0.3 %. The stops
  give nothing there (the front spring is 0.11 m into the 0.25 m before its stop) and the
  dampers 0.2 %. Two things take 5 % off the closed form, and nearly cancel: the brake's
  torque slows each wheel's own spin as well as the car's, so the ground gets
  `F m / (m + sum I_w / r_w^2)`, 0.93 of the brake's force measured (112 kg of wheels' spin
  on 1200, the mass the drivetrain's step counts for a launch); and a strut's ray, cast
  along the pitched body's axis, meets the ground `h_m tan(theta)` behind its mount (`h_m`
  the mount's height), so the front springs work on a shorter arm and the rear ones on a
  longer one: the pitch stiffness is `k L^2 - h_m m g`, 3 % less. **The peak of the dive is
  in the last fifth of a second**, as the car nears rest: the slip a braked wheel keeps is
  measured against a metre a second at least (`SLIP_SPEED_MIN_MPS`), so the same lag of its
  rim is the more slip the slower the car, the tyres give up to 1.45 of what the brake
  asked, and the nose ends 19 to 21 % further down than while the car rolled: 1.42, 1.18,
  0.93 and 0.60 degrees, 1.15 to 1.16 of the closed form (1.25 with a brake of 3000 N: the
  end is the tyre's doing and hardly the brake's). So a test that measures the dive lets the
  car roll level first: a body given speed by an impulse, without its wheels' spin, is
  braked by its sliding tyres for a sixth of a second and is still 0.77 degrees into that
  dive ten ticks on (the 0.64 of the closed form that `design/physics.md` first reported
  was that level, not the model).
- **Known, for step 2** (until it came, 2026-12-04). Step 1's side forces were sized at the
  contact point and applied 90 % towards the centre of mass with a roll influence of 0.1, as
  the library did. That fed the body's roll: a vehicle without damping rolled up (1.6 to 20
  degrees in 120 periods on the default car); with the default dampers it settled in ten. Step
  2 applies the tyre's force at one point, the contact.

## Step 2: tyre forces from slip

- **Slip.** Per wheel, from the wheel's own spin (a state: `wheel_speed_rad_s`, integrated in
  the substeps from the drive and brake torques and the tyre's force) and the contact point's
  velocity: the longitudinal slip ratio and the slip angle.
- **A tyre force model.** The longitudinal and the lateral force as functions of slip and load
  after the Magic Formula of the literature (four coefficients per direction as data, with
  defaults for a road tyre), or a brush model where that is simpler to test; combined slip by
  the friction ellipse (a tyre that brakes hard steers less); load sensitivity (twice the load
  gives less than twice the grip); a relaxation length, so the force builds up over the first
  part of a metre rolled and a standing car does not jitter. A self-aligning moment for the
  steering, which moves a steering the driver has let go of (*Step 8*).
- **Grip per surface.** The terrain's materials and the solids' materials already name what
  they are made of (the step sounds use them). A surface table maps each to a friction
  multiplier and a rolling resistance (asphalt, concrete, gravel, grass, mud, sand, snow, ice),
  data of the world with named defaults. Wet surfaces from the weather multiply them.
- **Oracles.** A steady circle at constant speed gives the lateral acceleration the tyre's peak
  friction allows (within a few per cent), and the car under- or oversteers as its axle loads
  and tyres say; a straight stop on asphalt from 20 m/s takes `v^2 / (2 mu g)` plus the
  build-up; on ice the same stop is about eight times longer; a handbrake turn rotates the car;
  a wheel spun on ice reports a slip ratio near one.
- **As built (2026-12-04).** `gamecraft-sim`'s `vehicle_dynamics` module, `design/physics.md`
  (*Vehicles*) and `decisions.md` of that date. What differs from the design above, and why:
  - **Six numbers a direction, and the load.** A wheel takes ten grip fields, any wheel's, with
    a tyre or without: `peak_friction` (1), `load_sensitivity` (0.1) and `reference_load_n`
    (4000 N) give the peak and `slip_stiffness` (20) and `cornering_stiffness_n_per_rad`
    (46 000) the slope at each load; `lateral_shape` (1.3), `longitudinal_shape` (1.65),
    `lateral_curvature` and `longitudinal_curvature` (0) are the curve's form. The peak is
    the friction times the load, a twentieth less at twice the reference load and never
    below half: the defaults are a road tyre, and a pack's are its own.
  - **Stored slip, not the slip of the moment.** The slip ratio read from the rim's speed is
    `-1` for a braked wheel that stands still and anything for one that rolls slowly: a force
    read from it would jump in one tick. So each wheel keeps a slip, lengthways and sideways,
    that the slip velocity winds into a spring over the relaxation length and the rolling
    relaxes: its closed form is exact in the substep, and it is never wound past the slip of
    the adhesion limit. It is damped by the slip velocity while the tyre holds (10 kN·s/m,
    fading out over the first metre a second, so that a landing does not ring), and a contact
    that moves under a tenth of a micrometre a second is still: a parked car is bit-identical
    tick to tick, brakes on or off.
  - **The spin is the wheel's state**, stepped in the substeps from the engine's torque, the
    brake's and the tyre's force, on the spin's inertia of 0.8 of the wheel's mass over its
    radius squared. A car thus gains its wheels' spin as it speeds up: 112 kg on the default
    car, which reaches 7.0 m/s in three seconds where 6.9 is measured.
  - **Combined slip** by the ellipse. The tyre's force is applied at the contact; the
    library's grip, the side friction stiffness and the roll influence are retired, and
    `friction_slip` is kept as data and no longer read.
  - **Grip per surface** is the world's `surfaces` table, by the name of a material: a share
    of the tyre's grip (`friction`) and a rolling resistance in place of the vehicle's own.
    The engine knows the table above by name (asphalt and concrete 1 and 0.012, gravel 0.6
    and 0.025, grass 0.45 and 0.065, mud and sand 0.35 and 0.2, snow 0.25 and 0.03, ice 0.1
    and 0.01; since step 4 the soft ones are soft ground, and name no less than their soil's
    shear strength and only the tyre's own rolling resistance: *Step 4*), so a world whose
    terrain names `ice` slides without an entry; an entry of the world's replaces the engine's. A wheel reads the material of the entity it stands on, else
    the ground's; a material of neither keeps the whole of its grip. On a surface of the share
    `s` the tyre's whole curve is `s` times itself, so it slides at the same slip and gives
    `s` of everything. How wet the ground is wets every surface: the share times
    `1 - 0.3 wetness`, the same 0.7 at 1 (until 2026-12-09 the rain itself wetted it at once;
    since then the ground's wetness follows the rain while the world plays: below, *As built*
    of that date). The
    rolling resistance is the mean, over the wheels on the ground, of what their surfaces
    name, the vehicle's own for a wheel whose surface names none. As with `materials`, a
    pack's `world.json` is where the table is edited; no command edits it.
  - **Oracles, as tests** (`gamecraft-sim`: `tests/it/tyre_grip.rs` and the module's
    `grip_tests`; `gamecraft-engine`: `tests/it/vehicles.rs`): the curve by hand at four
    slips, its slope at the origin and its peak against `peak_friction x load`; the ellipse
    scaled; a steady turn at 8 m/s and 20 degrees whose sideways forces are `m v (turning
    rate)` within 5 %; a locked stop whose distance is `v^2 m / (2 F)` within 5 % at 0.63
    of the peak; a stop on the default brakes, the rear locked and the fronts not, a third
    longer than the closed form; a car at rest bit-identical and, on a hill of 5.7 degrees,
    still within a micrometre over five seconds until it is let go; a wheelspin read as a
    slip ratio; two runs equal; on ice the same locked stop 8.5 times longer (11.8 m against
    1.4 m at 5 m/s) with every wheel reading the ice and a tenth of its grip, a wheel spun
    on ice at a slip ratio over 0.9 and the car at 0.19 m/s after a second, asphalt under
    full rain stopping 1.39 times longer at 0.7 of its grip (a world of steady rain, whose
    ground loads soaked). Closed since: the limit circle (an oracle since 2026-12-09, the next
    bullet), the handbrake turn as an oracle (the handbrake came with step 3, the swing of the
    tail with step 8, 2026-12-09), the self-aligning moment for a steering that is itself a
    state (step 8), and a wet surface that dries (2026-12-09, below).
  - **The limit circle, as an oracle** (`gamecraft-sim`: `tests/it/limit_circle.rs`,
    2026-12-09). The default car is towed along the way it goes, as a cable would, so that
    no tyre force is spent on gaining speed: its steering held at 5 degrees on a flat pad,
    its speed raised by 2 per cent of its circle a second until it no longer holds the
    radius. The closed form of the limit is in the test: the load a steady turn at `a` moves
    to the outer wheels, `c a`, and the four tyres' peaks under it, which give
    `A a^2 + m a - 4 p(F0) = 0` with `A = 4 mu k c^2 / F_ref`; the car holds the turn only
    while its inside wheels carry something, so the lesser of that root and the lift `F0 / c`.
    A tick under a metre a second is not counted: a tyre reads its slip at no less
    (`SLIP_SPEED_MIN_MPS`).
    - **On ice the car reaches it.** The highest steady lateral acceleration is 1.12 m/s^2
      (0.11 g) with the default wheels and 1.03 m/s^2 with wheels of 8 kg, where the closed
      form gives 1.11 and 1.03; the radius held is 29.9 m where the steering gives 29.7 m; no
      tick at speed asks more than 1.7 per cent over the circle; the limit is the surface's
      share (0.1) of the same wheels' circle on asphalt within 1 per cent.
    - **On asphalt it lifts its inside wheels where the closed form says** (since 2026-12-10;
      before, the next bullet). The load moved is `c a` with
      `c a = m (a + g sin(roll)) h / (2 t)`: the body leans over its tyres' contacts, where its
      grip enters it. It rolls 0.0146 radians per m/s^2 (0.84 degrees per tenth of a g), so `c`
    is 366 N per m/s^2 and an inside wheel is empty at 8.97 m/s^2 with the default wheels and
    8.23 m/s^2 with 8 kg ones, both under the tyres' root (10.0 and 9.3 m/s^2). The car runs
    wide at 8.64 m/s^2 (0.88 g, 16.4 m/s on 31.0 m) and at 8.03 m/s^2 (0.82 g): 0.96 and 0.98
    of the closed form, its inside wheels carrying nothing when it does. No tick at speed asks
    more than 0.87 and 0.86 of the circle.
    - **The load a steady turn moves is the closed form's** (`2026-12-10`). From 0.3 to 7.1
    m/s^2 on asphalt and from 0.3 to 0.7 on ice, a reading a second: within 1 per cent of
    `m (a + g sin(roll)) h / (2 t)` above 1 m/s^2, and within 2 per cent at 0.3. The roll
    gradient is read in the pad, not derived: it is the springs and the tyres in series (the
      springs' 36 kN/m, about 32 kN/m for the two together by that gradient, over a track of
      1.6 m) with the body's weight leaning. In a steady stop the front wheels gain `m a h / (2 L)` within 1 per cent (556 N against 558 at
    2.8 m/s^2, measured once): in pitch the lean adds nothing measurable, in roll it is a
    seventh of the whole at 0.7 g.
    - **What was wrong until 2026-12-10: 1.42 times the load moved, and the car wide at
    0.74 g.** In the step as first built the body's acceleration and its angular acceleration,
    which every strut's equation takes for the wheel's mount, were summed from the forces and
    the torques gathered before the tyres' grip was added. In a turn or a stop the grip is
    most of what the body feels sideways and lengthways, so each mount seemed to accelerate in
    a roll or a pitch that was not there, and its wheel took that for a force along its strut:
    `m_w (m_b h / I) (t / 2) a`, 80 N per m/s^2 on each of the default car's wheels. The car
    ran wide at 7.26 m/s^2 (0.74 g), 0.71 of the closed form, the light wheels (less of the
    false force) at 0.81. The struts are stepped after the grip now; the test was red at 1.19
    to 1.21 times the closed form and is green. A stop dove under a quarter too little for
    the same reason.
    - **Braking in a turn stays inside it.** From 0.7 of the pad's limit, braked at full pedal
      with a third of the circle's force, with the default brakes (10 kN) and with four times
      those, the steering kept, on asphalt and on ice: no tick at speed asks more than 3 per
      cent over the circle, and the lateral part drops as the braking rises. The share of the
      turn kept, from 0.2 to 0.6 s after the brake: on asphalt 1.02, 0.83 and 0.65; on ice
      0.95, then 0.91 for both, which lock the wheels.
  - **The hashes.** Four scenes with a car moved and were re-pinned natively and in wasm
    with the reason: `vehicles-straight-turn-stop`, `vehicle-seats` (a checkpoint later),
    `vehicle-suspension-drop` and `vehicle-slope`. Every other hash stayed. Re-pinned natively
    on 2026-12-10, with the struts stepped after the grip: `vehicle-suspension-drop`,
    `vehicle-soft-ground` (a millimetre more of rut under its fourth wheel where it stopped),
    `vehicle-drivetrain` and `handbrake-turn`; the four above kept theirs. The two plays of
    Ridgeback Run moved too: its car was retuned (brake bias 0.6 to 0.86, tyres 190 to
    150 kPa) and the laps recorded again with the same driver, 94.0 s dry and 116.6 s in
    the rain for 95.0 and 115.5 (`decisions.md` of that date); the rain lap again on
    2026-12-21, for run-water's soaked soft ground, with the driver braking for the hollow
    and the jump (125.8 s), and that afternoon for the jump only (122.7 s).
  - **As built (2026-12-09): a wet surface that dries.** One number for the whole world, the
    `wetness` of the ground in `environment` (0 dry, 1 soaked), which every wheel's share of
    its grip reads in place of the rain: the share times `1 - 0.3 wetness`, the same 0.7 at
    1. On the fixed tick it moves in a straight line towards the rain: up by
    `wetting_rate_per_s` while the rain is heavier than the ground is wet, down by
    `drying_rate_per_s` once it is lighter, and it stops exactly at the rain. The rates are
    the world's data (above 0 and at most 1 a second; the defaults 1/60 and 1/600: a minute
    from dry to soaked, ten minutes from soaked to dry), written only when set and refused
    out of range naming the field.
    - **A world loads as wet as it rains.** A document that says nothing (`wetness` null) is
      as wet as its rain from the first tick, so every world of steady rain drives as it did,
      to the bit. A document may say otherwise (a road still dry under a shower that has just
      begun: `"wetness": 0.0`), and a run a session keeps writes the wetness only while the
      ground is not as wet as it rains.
    - **The rain is followed, not copied.** While the world plays, a change of `rain`
      (`environment.set`, a script, a game master) leaves the ground where it stood, and it
      wets or dries towards the new rain over the minutes the rates say: a shower that stops
      leaves a road slippery for a while. The rain a world is given before its first tick is
      the weather it starts in: the ground is as wet as that rain, at once. `wetness` given
      soaks or dries the ground at once,
      and `wetness` null together with a new rain is that rain's value at once. A document
      that is not played keeps only what it says.
    - **In the hash only where it differs.** The tick writes `wetness` into the running
      world only while the ground is not as wet as it rains; the state hash writes it then
      and only then, and the text the static hash is taken of leaves it out altogether, so a
      world of steady rain hashes as before, and two runs whose grounds start differently
      hash alike once both are as wet as the rain. `sim.state` lists `wetness` on the same
      condition; `world.inspect`, `environment.set` and `gm.overview` always say how wet
      the ground is, with the rates in force.
    - **Oracles, as tests** (`gamecraft-sim`: `tests/it/wetness.rs` and the module
      `wetness`'s; `gamecraft-engine`: `tests/it/wetness.rs`; `gamecraft-world`: the
      validation's): the rise and the fall in closed form, by the engine's rates and by a
      world's own; the car of `tyre_grip.rs` launched at 5 m/s and stopped on locked brakes
      right after the rain stops (the soaked stop, 0.7 of the grip) and ten minutes later
      (the dry one: the soaked stop 1.3 to 1.6 times further), half dry in between; every
      run twice, to the bit; a world that says nothing and one that says the rain's value
      equal; the hash apart only while the wetness is; the refusals naming the field; a
      rain turned on over a dry world read `0.0` the same tick and a sixth of the way in ten
      seconds. The scene `surface-dries` of `gamecraft-wasmcheck` (a car stopped four times:
      while the ground wets, soaked, half dry and dry) pins the bits natively and in wasm.
    - **Not yet:** the picture, which draws the rain's own wet look and no puddles that
      follow the wetness; and the wetness is one number for the world, not per surface or
      per place (a road under trees is as wet as the open field).

## Step 3: the drivetrain

- **The engine.** A torque curve as data (points of engine speed and torque, linear between),
  idle and limiter speeds, the flywheel's inertia, engine braking. The throttle input of
  `sim.input` asks for a share of the curve.
- **The clutch and the gearbox.** Gear ratios and a final drive as data; a clutch that slips
  while it closes (its capacity as a torque); an automatic mode (shift points by engine speed
  and load) and a manual mode (`gear_up`, `gear_down`, `clutch` as input, keyed in the controls
  file like any action); reverse.
- **Differentials and the transfer case.** Per axle an open, a locked or a limited-slip
  differential (its bias ratio as data), and between the axles for four-wheel drive; locks that
  a driver switches while driving (`diff_lock` as input). With an open differential one wheel
  in the air spins and the car stops; locked, it climbs out. That is the off-road game.
- **Brakes.** A brake torque per wheel and a bias front to rear; a handbrake on one axle.
- **Oracles.** Top speed where the engine's power meets drag and rolling resistance; the time
  from 0 to 100 km/h within a band the power-to-weight ratio sets; a shift drops the engine
  speed by the ratio of the gears; one wheel in the air with an open differential: no progress,
  with the axle locked: progress.
- **As built (2026-12-06).** The `drivetrain` and `brakes` blocks of the `vehicle` component
  (`gamecraft-world`'s `drivetrain` module), `gamecraft-sim`'s `drivetrain` module,
  `design/physics.md` (*Vehicles*, *Seats*), the commands of `control-protocol.md` and
  `decisions.md` of that date. What differs from the design above, and why:
  - **Two blocks, every number with a named default.** `"drivetrain": {}` is a small car's: an
    engine whose curve gives 105 N·m at 800 rpm, 130 at 3000 and 92 at 6500 (its idle the
    first speed, its limiter the last), a flywheel of 0.2 kg·m² that brakes by 40 N·m, a
    clutch of 300 N·m, five gears (3.5, 2.0, 1.4, 1.0 and 0.8) over a final drive of 3.9 that
    shift by themselves, and the axles over the wheels with `drive` true, grouped by their place
    along the vehicle, each open. `"brakes": {}` is 900 N·m on a front wheel, 0.65 of the whole
    to the front and a handbrake of twice the torque on the wheels furthest back. A world
    without the blocks keeps the force model of before, `engine_force_n` and `brake_force_n`,
    and every hash it had.
  - **The engine is held at its idle.** Under the idle the torque of its curve comes back over
    a quarter of the way down, whatever the throttle, so a closed throttle never stalls it and
    a car in gear at a standstill holds still to the bit, like one without an engine. Over the
    limiter the fuel is cut.
  - **The clutch is decided per substep in closed form**, against the forces the tyres give as
    the wheels' model has them at the start of the substep: within its capacity it is locked and
    carries exactly the torque that keeps the engine and the gearbox at one speed, else it slips
    at its capacity from the faster side to the slower, never taking the engine under its idle
    nor over its limiter. That last bound only eases the clutch: past the limiter already, the
    engine comes back by itself and the clutch never drives the wheels (2026-12-24: it threw
    a machine that rolled down a slope through a shift). What holds a driven wheel back is the tyre and the brake together:
    the brake's torque counts in the lock, so a stop in gear is 5 % longer than one with the
    clutch down (the flywheel is mass) and a handbrake in gear meets the flywheel's resistance.
    Over a launch the engagement is 0.3 at a standstill and all of it once the wheels turn as
    fast as the idle in the gear.
  - **A shift is rev-matched.** It opens the clutch for 0.25 s, cuts the throttle and engages
    the gear at half way; over the second half the engine is brought to the new gear's input
    speed, so the clutch meets the wheels in step instead of at its capacity. An automatic
    shifts up where its up-shift point lies, the idle plus 85 percent of the way to the limiter
    under full throttle, and down under its down-shift point, once the lower gear keeps the
    engine under 98 percent of the limiter; both points move together with the throttle (0.55
    of the way at a closed throttle), so a gear it has just shifted down into is never past its
    up-shift point. A throttle asking the other way takes it to reverse or to first under
    0.5 m/s. A manual changes on `gear_up` and `gear_down`, once a press, also when the button
    is let go and pressed again between two ticks.
  - **The differentials.** An open one shares the torque evenly, whatever the wheels do; a
    limited-slip one moves a friction torque, capped at its bias ratio (2), from the faster
    side to the slower; a locked one turns both wheels at one speed, their new spin in closed
    form from their momenta, their tyres' slip damping and their brakes. The transfer case
    between the axles is the same, between axle speeds. `diff_lock` locks and unlocks every
    differential marked `lockable`.
  - **The brakes are a torque with a bias.** 900 N·m and 0.65: the rear keeps 485 N·m and its
    margin on the unloading it gets under a stop, so the default car brakes with every wheel
    rolling, in gear or out. The front wheels are those the block names or those that steer,
    and the handbrake holds the wheels it names or the wheels furthest back. The force model's
    10 kN stays as it is for the worlds that have it: it is theirs, and its hash.
  - **Oracles, as tests** (`gamecraft-sim`: `tests/it/drivetrain.rs` and the module's unit
    tests; `gamecraft-engine`: `tests/it/drivetrain.rs`): a parked car with an engine holds
    still to the bit where one without does; through the gears the engine follows the wheels
    and the limiter brakes in top; the top speed within 3 percent of the closed form where the
    engine's power meets drag, and the same from 18 m/s launched; 0 to 100 km/h in the band the
    power-to-weight ratio sets and within 15 percent of a quasi-static integration; engine
    braking within 15 percent of the curve's closed form, the flywheel counted as mass; an even
    brake split locks the rear and 0.65 keeps it rolling, with 900 N·m at a front wheel and
    0.35 of it over 0.65 at a rear one; the flywheel is mass in a stop in gear; a handbrake
    turn with the clutch down slides the rear half as much again as plain braking; reverse and
    back again through the forward gears; a manual shifts once a press and locks on the
    toggle; one wheel in the air, an open differential gives little and a locked axle pulls;
    two runs bit-identical and what the driver pressed counts in the hash; every pedal refused
    with its sentence.
  - **The hashes.** A drivetrain's state is hashed under a mark of its own, only while the
    vehicle has a `drivetrain` block, and the new pedals only while one is asked: no scene
    without the blocks moved. `cargo xtask wasm-hash` (2026-12-06): 56 scenarios, 1915
    hashes, natively and in wasm bit-identical, 22 of them this scene's; the pins of every
    scene without the blocks are those of before.
  - **The scene** (`vehicle-drivetrain` of `gamecraft-wasmcheck`, pinned natively and compared
    in wasm): the same car twice beside a ditch a metre deep, its right rear wheel, a driven
    one, hanging over it while the other three stand, then eight seconds at full throttle,
    hashed every second. With the axle open the engine spins the wheel in the air: the car
    goes 0.8 m in two seconds and the wheel finds the ramp out of the ditch only after four.
    With it locked the wheel on the ground pulls: 2.7 m in two seconds and out of the ditch
    in 2.2, and 54 m in eight against 17. (Re-pinned 2026-12-08 with the launch below: a
    slipping clutch passes what the engine gives, up to its capacity, where before it passed
    its whole capacity of 300 N·m from an engine of 130 at most, which launched the small car
    harder than its engine can: the pins read 3.8 m, 1.9 s and 67 m.)

- **The vehicle sprint (2026-12-08): a heavy 4x4 on a road.** The test vehicle is the generic
  one of the public numbers, no maker's: 5500 kg on a 3.30 m wheelbase and a 1.86 m track, 37-inch
  tyres (0.47 m), a diesel of 190 hp at 3400 rpm and 520 N·m at 1800 (its curve from 300 N·m at
  700 rpm to the governor's cut-out at 3600), a flywheel of 0.8 kg·m², a clutch of 900 N·m, four
  gears (4.08, 2.59, 1.59, 1.0) over a final drive of 5.13, permanent four-wheel drive over a
  limited-slip centre differential of bias 3 that locks, brakes of 4500 N·m with 0.6 to the
  front and a handbrake of 5000 N·m at the rear, anti-roll bars, and `steering` of 60 deg/s. It
  is the world's data (`gamecraft-sim`: `tests/it/drive.rs`; the engine's `tests/it/drivetrain.rs`
  adds the same by `vehicle.add` and drives it by `sim.input` records), not the engine's.
  - **Oracles and what they measure.** 0 to 100 km/h on dry asphalt in 15 to 25 s (the bound
    beneath is the kinetic energy over the rated power, 15 s): **23.4 s** through gears 1 to 4,
    no wheelspin. Top speed 110 to 125 km/h (the governor in direct gear on the tyre:
    3600 rpm is 124.5 km/h, and the tyre's deflection and slip make it less): **115.1 km/h** in
    fourth at 3599 rpm. From 80 km/h to rest in 30 to 45 m: **38.8 m at 0.65 g**, every wheel
    rolling, the torques 4500, 4500, 3000, 3000 N·m. The turning circle kerb to kerb 14 to 17 m
    (a wheelbase of 3.3 m at 30 degrees of lock puts the outer front wheel on 7.4 m: Gillespie
    1992, chapter 6): **15.5 m** at 1 m/s. A lane change at 60 km/h: **3.0 m sideways, 1.5
    degrees of roll, the least wheel load 9169 N, no wheel off the ground**. A 20 degree slope of
    gravel, started from rest 60 m down it with the centre differential locked by the driver
    (`diff_lock`): it climbs (135 m in 30 s in first). Two runs agree to the bit.
  - **What was wrong, and why it is fixed so.** (1) *A heavy car would not start on a hill:* the
    engine was held at its idle while the clutch slipped under an open throttle, so the wheels
    got the idle's torque only. Now the clutch is **open** while the engine revs, by its own
    torque, to its launch speed: the lowest speed of its curve's greatest torque, between the
    idle and the limiter and at most 2.5 times the idle (`LAUNCH_SPEED_OVER_IDLE`: where a torque
    converter stalls its engine). From there the clutch passes its whole capacity towards the
    wheels, and locks as the two speeds meet. No number was fitted: the launch is a phase of the
    solve, not a parameter of the world. (2) *Rolling back in a forward gear shifted up:* the
    gearbox read its input speed unsigned. It is signed now, so rolling back never shifts up.
  - **The steering rate.** `steering {rate_dps, half_rate_mps}` of the vehicle: the wheels turn
    towards the lock asked for at `rate_dps` over `1 + (speed / half_rate_mps)^2`: at a
    standstill the wheel goes end to end in about a second (60 deg/s over 60 degrees of lock),
    at 20 m/s a sixth of it (6 degrees in half a second, the full lock in 2.5). Asked nothing,
    the wheels went back to the centre at the same rate until step 8 made them a steering of
    their own, moved by the tyres (*Step 8*). A world without the block takes the lock at once,
    and its hash is what it was.
  - **The back pedal and the handbrake.** See `design/physics.md`, *Seats*.

## Step 4: soft ground

- **Sinkage and resistance.** On a soft surface (mud, sand, snow, a ploughed field) a wheel
  sinks until the ground carries its load, after the pressure-sinkage relation of the
  terramechanics literature (its constants per surface as data); the sinkage adds a rolling
  resistance (the wheel climbs out of its own rut all the time) and lowers the grip a narrow,
  hard tyre finds. Wide, soft tyres sink less: a lower tyre pressure is a real choice.
- **Ruts.** A wheel that sinks leaves its track in the ground: a deformation layer of the
  terrain, cells of a fixed size with a depth each, owned by the running world (simulation
  state, hashed, saved by `sim.save`, and kept into the document only when the session is told
  to keep the result, AGENTS.md rule 6). The next wheel in a rut follows it and sinks less (the
  ground is packed); the renderer draws the layer on the terrain and the ground height queries
  see it. A cap on the cells and a slow recovery keep it bounded.
- **Mud that holds.** On deep mud the resistance can exceed what the drivetrain gives: the car
  is stuck until a driver locks a differential, lets air out of the tyres, rocks back and forth,
  or is towed (a joint from step 7 as a rope).
- **Oracles.** Sinkage under a static load matches the relation per surface; a car that drives
  over the same mud twice sinks less the second time; on deep mud an open differential stalls
  and a locked one crosses; halving the tyre pressure lowers the sinkage.
- **As built (2026-12-06).**
  - **The soil is data.** A surface of a world takes a `soft` block (`gamecraft-world`'s
    `SoftGround`): Bekker's pressure–sinkage relation, `p = (k_c / b + k_phi) z^n`, by `n`,
    `k_c_pa` and `k_phi_pa`; the soil's shear by Mohr–Coulomb, `cohesion_pa` and
    `friction_angle_deg`; `slip_sinkage_m` and `recovery_mps`; and since 2026-12-21
    `softening`, the share of the ground's strength a soaked cell of the runoff layer takes
    (`run-water.md`, *How much a soaked ground gives way*). Every field has its default and
    its range, validated by member path. The engine's rows are rows of the literature's table
    (`vehicle-dynamics-research.md`, *4.2*), chosen that the default car (1200 kg, its rear
    wheels driven, tyres at 220 kPa) drives on mud, sand, a ploughed field and a snow road and
    bogs down in deep mud: mud is a damp loam (a sandy loam at 15 % moisture), deep mud the same
    soil saturated (22 %), sand is dry sand, a ploughed field a firm tilled loam (23 %); the
    snow road is an estimate, since no row of the table lets a car tyre sink under 40 cm in
    natural snow. A soft surface's `friction` names no less than its soil's shear strength, and
    its `rolling_resistance` (0.02; deep mud 0.03, a snow road 0.015) only what the tyre pays of
    its own in a rut: the rut's compaction is a resistance of its own. Before this step mud and
    sand named 0.35 and 0.2: stand-ins for what is modelled now.
  - **Sinkage.** A wheel on soft ground sinks until the ground carries what its strut gives:
    the spring, the stop and the anti-roll bar, followed at 12 kN/s, for Bekker's relation is
    for a load that stays and not for the spike of a car settling onto its springs. Two modes: a
    round tyre where the ground bears less than the tyre carries (the closed form of the rigid
    wheel, `z = (3 W / ((3 - n) b sqrt(D) k'))^(2 / (2n + 1))` with `k' = k_c / b + k_phi`), and
    a flattened one where the ground bears the inflation pressure and the carcass's part
    (`p_i + p_c`, `p_c = 33.8 kPa m / (2.75 sqrt(W D))`): a lower tyre pressure sinks less only
    there, on firm but yielding ground or under a heavier vehicle. The sinkage is capped at the
    wheel's radius, and the plane the wheel stands on is lowered by it. A wheel in a rut sinks
    at least to the rut. The ground's answer and the spring that asks for it are a loop stepped
    once a tick: a wheel closes at most half the loop's gain (the sinkage a newton buys, times
    the stiffness the strut answers a sinkage with) of its distance to the answer in a tick, and
    1 m/s at most. Without it a wheel on ground as weak as deep mud rocked its car from its
    stops, tick by tick, and launched it (found 2026-12-06); with it a wheel creeps into a deep
    rut in half a second. Within a tenth of a micron of the answer a wheel stands still, so a
    parked car's state holds still, on deep mud with the rest. A vehicle held at rest (a body
    still before and after the step, on all its wheels) keeps what its wheels had, the load
    included, once any of them has sunk; until then the load this step gave stays, so that
    ground which turns soft under a standing car (`surface.set`) is answered at the next tick
    (2026-12-07). Kept on after the sinking too, the load went on following the strut's at
    12 kN/s while the car stood, each step bought another sinkage, and a car parked in its ruts
    in mud never held still to the bit (found 2026-12-08).
  - **Grip.** The soil's shear strength, `c / p + tan(phi)`, caps the tyre's grip: a narrow, hard
    tyre finds less, as its pressure is higher. Where the soil gives way before the rubber does,
    a sliding contact shears the soil, and its thrust grows with the slip displacement along the
    patch to the soil's full strength (Janosi and Hanamoto: `1 - (1 - e^(-j/K)) / (j/K)`, the
    contact taken as 15 `K` long), whatever share of its peak the tyre's curve leaves a slide.
  - **The rut's resistance.** The work of a rut is a force on a wheel that rolls over fresh
    ground: `b k' z^(n + 1) / (n + 1)` for a round tyre, `b p z` for a flat one, from the depth
    the cell had when the wheel came into it. It is paid over the length of the cell as the wheel
    rolls over it, once: a wheel that follows in a rut pays only what it sinks beyond it, and a
    wheel that stands and spins nothing. The adapter gives it as one impulse at the centre of
    mass, against the way the body rolls, never more than what stops the body, and what the
    wheels read is what was applied.
  - **The layer.** `Ruts` (`gamecraft-sim`'s `ruts` module): cells of 0.25 m with their depth,
    the pressure that sank them and the tick they were last stood in; at most 65 536, the cell
    stood in longest ago making room (`sim.state` says how many went). A cell springs back at its
    ground's `recovery_mps`, exactly, and a wheel that stands in a rut keeps it. Hashed under a
    mark of its own only while there are cells; `sim.stop` with `keep` writes them into the
    document's `deformation`, each cell with how fast it springs back where that is not the
    engine's mud's (`recovery_mps` of the cell, since 2026-12-21: before, a rut kept on snow
    or a ploughed field sprang back at the mud's rate in the next run; `design/save.md`, *A
    site that is saved mid-job*), and a run starts from them (AGENTS.md rule 6). While a run
    plays the terrain itself is not touched: `query.ground_height` answers `rut_depth_m` and
    its height less the rut, `world.inspect` the layer's cells and its deepest rut, and the
    renderer draws the layer over the terrain (`gamecraft-render`'s `ruts`), a dark band per
    depth, as the host hands it the layer. In a rut that is deeper than its load digs, a wheel
    stands in ground that was packed before it came: the pressure read is the relation's for
    its own load's sinkage.
  - **The self-aligning moment.** A tyre's pneumatic trail is 8 % of its radius while it hardly
    slides, and shrinks to nothing at the slip where its sideways force peaks; the moment of the
    trail about the steering axis is `aligning_torque_nm` of `vehicle.inspect`, to the right in a
    turn to the left. This step read it and applied nothing: applying it would have moved every
    turning car's hash, and the steering had no model of its own. Step 8 gives it one, to the
    vehicles that have a `steering` block only, so the hashes of every other world stay.
  - **Not modelled, and said so.** The ruts do not change the grip or the sinkage of the ground
    beside them (multiple passes pack a soil further; a second wheel finds the cell as the first
    left it, and no more); nothing tows a car yet, rocks it or lets air out of its tyres by a
    command; what a wheel's slip digs is transient, and the rut keeps the load's depth. Two
    oracles of the list above are not what this ground shows: a second pass over the same mud
    pays no new rut but sinks as deep as the first, and on deep mud the soil has grip to spare
    (a sandy loam's angle of shear), so the rut holds the car and not a spinning wheel: a
    differential lock changes nothing there. The rest are tests (`gamecraft-world`:
    the block's defaults, ranges and rows; `gamecraft-sim`: unit tests of the closed forms and
    `tests/it/soft_ground.rs`; `gamecraft-engine`: `tests/it/soft_ground.rs`): under a wheel of
    2943 N, the default car's, the mud gives 2.9 cm at 130.5 kPa, deep mud 20.6 cm, sand 8.0 cm
    at 95.6 kPa, a ploughed field 1.5 cm at 161.4 kPa and a snow road 2.3 cm, where the tyre
    flattens; a 3 t vehicle on the mud 6.2 cm at 220 kPa and 2.3 cm at 110 kPa; a tyre 10 cm wide
    sinks 5.3 cm where one of 20.5 cm sinks 2.9, and a heavier load sinks deeper; only new depth
    is paid for, and a flat tyre's rut as `b p z`; a parked car stands within what its load sinks
    and a third more (the rut it dug as it was set down it keeps), the ground under it carries
    what the relation gives, to the pascal, and it holds still to the bit, deep mud with the
    rest; the default car drives on mud, slower than on a road, in ruts of 2.5 and 3.9 cm, and
    bogs down in deep mud, to its hubs, under 0.6 of the way it made on mud; a rut holds a
    coasting car back harder than a road, and sand harder than mud; the wheels that follow in a
    rut pay under half of what the first pays; a rut springs back whole in the time its recovery
    names; half the tyre pressure sinks 0.6 cm for 1.5 cm on a ploughed field and the same rut
    on sand; two runs bit-identical; the kept document carries the layer, a new run starts from
    it, an undo takes it out, a save and its load agree on it and on every hash after; on firm
    ground no sinkage, no rut, no soil, and the example world's hashes are those it had.
  - **The hashes.** A wheel's sinkage, its rut cell, the fresh ground left in it and its load are
    hashed under a mark of their own, only while a wheel sank; the layer under its own, only
    while it has cells: no scene on firm ground moved. `cargo xtask wasm-hash` (2026-12-06):
62 scenarios, 2310 hashes, natively and in wasm bit-identical on the branch that merges
    this step (2026-12-07), 15 of them this scene's (`vehicle-soft-ground`, new); the pins of
    every other scene are those of before.
  - **Loose soil (2026-12-21).** Soft ground is no longer only what a surface says: where the
    soil layer of the document (`soil.md`) lies deep enough under a wheel on the ground, the
    wheel stands in the soil's loose softness (`Soil::soft`, the same block) with a share
    that eases from nothing at 5 cm to all at 30 cm, and in the surface's own softness under
    it with the rest. A stand carries the two grounds (`SoftStand`: `ground`, `own`,
    `loose`), and the plan blends what each answers: Bekker's sinkage and pressure, the grip
    the soil leaves, the rut's compaction work, slip sinkage and recovery. A wheel over no
    loose soil takes the old path to the bit. The scene `vehicle-loose-soil` (a heap made by
    `soil.put`, a loaded truck that sinks 13 cm into it and goes on) pins it natively and in
    wasm; its pins are the only ones it adds, and none moved (`soil.md`, *Loose soil under a
    wheel*).

## Step 5: a game that shows it

An example game of the engine's own design built on steps 1 to 4: a short off-road or rally
course with a goal, a timer and a score, menus and the controls shown, held to the definition of
done of every example (`roadmap.md`, *What done means for an example*).

Built 2026-12-08 as **Ridgeback Run** (`examples/ridgeback-run`; its README has the rules): a
time trial of one lap, 1.2 km, across a generated ridge, through eight gates in order and
before four minutes; a missed gate or a reset costs ten seconds, and a car on its side or its
roof for ten seconds has lost. Dry and in the rain, with a best time per weather.

- **The car is the engine's, as it is:** 1350 kg on four wheels of step 1 (a tyre that holds
  air on a spring and a damper), the forces of step 2 from slip, the drivetrain of step 3 (a
  torque curve, a five-gear automatic gearbox, a locked transfer box, limited-slip
  differentials, the rear one lockable from the key) and the soft ground of step 4: in the mud
  of the hollow the wheels sink 2.5 to 4 cm and the soil's shear strength bounds what they
  give.
- **The ground is three of the engine's surfaces:** gravel on the road (friction 0.6), grass
  off it (0.45: leaving the road costs grip), mud in the hollow (0.6, but soft ground). A
  terrain layer says what it is made of (`made_of`), and a wheel finds the material of the
  layer painted under it (`World::ground_material_at`; the `material` of `query.ground` and of
  each wheel of `vehicle.inspect`). In the rain every surface holds 0.7 of its friction.
- **A lap driven by a script of inputs is bit-exact.** `tools/drive.py` drives with the engine
  in the loop (pure pursuit on a bicycle model, a corner speed from the curvature of the road
  ahead, the throttle held back while a wheel slips) and writes what it sent; `play` replays
  it to one state hash, natively and as wasm (`gamecraft-wasmcheck`:
  `ridgeback-run-playthrough`, `ridgeback-run-roofed`). The same driver does the lap in 94.0 s
  dry and 122.7 s in the rain, on the car retuned on 2026-12-10 (brake bias 0.86, tyres at
  150 kPa: 95.0 and 115.5 on bias 0.6 and 190 kPa until then, and with a stop that dives as
  it should that car spun in the braking turn into the hollow). In the rain the driver brakes
  for the jump as for a corner, 6 m/s at the take-off, since run-water (2026-12-21): a wheel
  on the soaked mud of the hollow stands on ground half as strong and sinks 2 to 4 cm, and at
  the dry lap's pace the driver's car leaves the road in the dip after gate 4 (the morning's
  driver slowed for the hollow too, at 10 m/s, and took 125.8 s; with the engine in the loop
  the hollow is taken at its corners' speed; `decisions.md` of that day). The gravel road is
  firm and loses nothing when soaked.
- **What the game asked of the engine**, built with it: the material and surface commands and
  a layer's `made_of`; a vehicle held at rest noticing ground that turns soft under it;
  `body.teleport {still: true}`, which a rule may run (the reset key, `decisions.md`); the
  expressions `speed`, `tilt` and `facing`; the HUD bindings `vehicle.speed_kmh`,
  `vehicle.gear` and `vehicle.engine_rpm`; records kept with `keep: "min"` (the best time of
  each weather, `design/records.md`); and a character that is not drawn (`visible: false`:
  the driver, for whom the engine has no seated pose).

Not done here: a seated pose and a model for the driver, a driver's seat that looks around
with the mouse, damage, pace notes, a second car on the course.

## Step 8: the steering's own state, and the handbrake turn

The two items step 2 left open: the self-aligning moment for a steering that is itself a state,
and the handbrake turn as an oracle. Built 2026-12-09 (`gamecraft-world`: the `steering` block's
`inertia_kg_m2` and `damping_nm_s`, a wheel's `pneumatic_trail_m`; `gamecraft-sim`:
`vehicle_dynamics`'s `SteeringModel` and the slide of a contact the handbrake locks;
`gamecraft-engine`: `vehicle.add`, `vehicle.set` and the catalog). What was built, and why:

- **Asked nothing, the steering is let go.** A vehicle with a `steering` block reads `steer` 0
  as *the driver has let go*. The angle of its steering wheels and how fast it changes are the
  steering's state (`steer_deg` of `vehicle.inspect`). Every substep the moment of each
  steering wheel's tyre about its axis, its trail times its sideways force, turns that state
  against the block's `inertia_kg_m2` and `damping_nm_s`: the rate takes the moment less the
  damping's, and the angle the new rate, as far as the lock. While the driver asks an angle the
  block's rate moves the wheels as before, and the moment is only read.
- **The numbers, and where they come from.**
  - *The trail* is a wheel's field, `pneumatic_trail_m` (0 to 5 m). Left out it is 0.08 of the
    wheel's radius, 2.8 cm on the default wheel: the size is an estimate of this repository, of
    the order public references give a road tyre (35 mm at small slip angles), kept where step
    4 put it. That it is greatest at no slip and shrinks to nothing at the slip where the
    sideways force peaks is the textbook's (Milliken and Milliken, *Race Car Vehicle Dynamics*,
    1995, chapter 2, *Aligning torque and pneumatic trail*), as step 4 already read it; a
    wheel given a trail of 0 has no moment and its steering does not align itself.
  - *The inertia*, `inertia_kg_m2` (0.05 to 1000), left out `STEER_INERTIA_DEFAULT_KG_M2` 4.29:
    two of the default wheels, each 35 kg and 0.35 m in radius, as discs about the axis.
  - *The damping*, `damping_nm_s` (0 to 1e5), left out 200 N·m·s: about critical for the
    default car, whose two front tyres turn the steering back with 2.5 kN·m per radian (twice
    the square root of that times the inertia is 205). On the 5.5 t 4x4 of the sprint, whose
    tyres give 13 kN·m per radian, the same damping leaves a damping ratio of 0.4: let go at
    8 m/s from half a lock, its steering is home within two degrees in a second and a half and
    never more than half a degree past the centre. A pack tunes it.
  - *The steering's own friction*: 5 N·m. A moment no greater than that, the kingpins' and the
    rack's resistance, moves a steering that is still not at all, so a car that drives straight
    with its steering let go keeps its hash to the bit, and a steering that has come home
    stays there.
  - *Under walking pace it stands.* Below 2 m/s over the ground (`STEERING_STILL_MPS`) a
    steering let go of does not move at all, in angle or in rate. The moment grows with the
    lateral force, and that with the square of the speed, so it is little at a crawl, where a
    driver turns the wheel by hand. And a tyre that has settled keeps the sideways wind-up of
    its body's bounce (200 to 400 N on each front tyre of the 4x4 at rest after it was dropped
    from 0.82 m; set down on its wheels it settles with 25 micronewtons, 2026-12-10) until it
    has rolled a relaxation length or two: no moment to steer by. Without the bound that
    wind-up kept the 4x4's released steering at 3.8° after it had settled, and the car crept
    and veered.
- **What it does.** A steering let go of in a turn comes back towards straight as the vehicle
  rolls, at about the moment over the damping (0.4 rad/s for 80 N·m with the default damping).
  Let go at 10 m/s from 20°, the default car's is home, within two degrees, in six seconds (its
  front tyres are at their peak at first, where the trail is nothing: it waits for the car to
  slow); let go at 15 m/s from 11°, home within half a degree in a second and a half, weaving
  past the centre once, by one to four degrees. Under walking pace and at a standstill it stays
  where it is: no tyre turns it. And it is hashed: the angle
  was already, under the steering's mark; its rate is hashed only while it turns, so a steering
  that stands still hashes as it did.
- **The handbrake turn.** The handbrake itself is step 3's: a torque on the wheels the `brakes`
  block names (left out, the wheels furthest back), or the brakes' force on those wheels
  without a block. What was missing is what a locked wheel does sideways. Step 2's friction
  ellipse leaves a wheel at full longitudinal slip a share of its sideways force (0.79 of the
  load on the default car's locked wheel, measured), so a locked rear barely swung the nose:
  a turn at 15 m/s went 68 degrees in a second and a half with the steering alone and 73 with
  the handbrake (a Python twin of step 2's model, before this step; 146 with the slide). A real
  locked tyre has no grip left to hold a turn with: its force is the sliding friction along the
  way its contact slides. So a wheel the handbrake holds, whose rim turns under a quarter of
  its contact's speed (`LOCKED_RIM_SHARE`), slides as a whole once its contact slides faster
  than 0.5 m/s (`LOCKED_SLIDE_MIN_MPS`): its sideways force becomes the curve's at full slip
  times the share of the slide that is sideways (0.09 of the load on that locked wheel),
  blended smoothly between rolling and locked, and between a creep and a slide. Its lengthways
  force is as it was. The floor is there for a car parked on a slope with its handbrake on: a
  tyre that hardly moves holds as a spring does, and exactly so under a tenth of a millimetre a
  second (`LOCKED_SLIDE_STILL_MPS`): the share is nothing, not a millionth of a billionth, so
  the parked car holds to the bit (a smooth step alone left that much, and a force differing in
  the last bit every tick, and the car drifted).
- **Only a wheel the handbrake holds.** A wheel the service brakes lock is step 2's tyre to
  the bit. A general rule for locked wheels moved the pinned scenes of Ridgeback Run, whose
  driver brakes in corners (50 of its 923 input records steer by more than 0.03 while braking;
  41 of 933 until the car was retuned on 2026-12-10);
  this one moves none, since no pinned play uses the handbrake and no pinned car has a
  `steering` block.
- **The fence.** A steering too light for its tyres at its `wheel_substeps` is refused, as a
  spring too stiff is: the tyres' aligning moment is a spring on the inertia and the damping a
  damper, each with its rate; the error names `steering.inertia_kg_m2`, the least inertia that
  stands, and the substeps that would do.
- **Oracles, as tests.** In `gamecraft-sim`: the steering's step against the closed form
  (moment over inertia, damping, the lock, the friction), the refusal and its advice, and a
  locked contact's forces (0.79 of the load sideways before, 0.09 after; a contact that slides
  sideways only keeps what it had; one that stands is step 2's tyre, to the bit), and a steering
  let go of that stands while its vehicle does, though its tyre is wound up, and turns back
  once it rolls; `tests/it/drivetrain.rs`: a car at 15 m/s with the wheel turned a third leads,
  within two seconds, the same turn without the handbrake by more than 60°, its rear wheels at
  full longitudinal slip from the first ticks and never locked without (the engine's drag on
  them while the clutch opens is the most it does to them); a steering let go at 10 m/s from
  20° and at 15 m/s, as above; `tests/it/drive.rs`: the 4x4 let go at 8 m/s from half a lock
  starts back at once, is home within two degrees in a second and a half and never more than
  half a degree past the centre, and with a damping of 1000 N·m·s turns back at the tyres'
  moment over the damping, tick by tick; at a standstill, and from rest, it stays where it
  is. (From rest takes a car that is straight: since 2026-12-10 the 4x4 of those tests is set
  down on its wheels. Dropped from 0.82 m until then, it bottomed out and its chassis struck
  the ground, which the library does not answer alike on both sides: three seconds on it
  still rolled, its front tyres held -65 N and +317 N of sideways wind-up, and from walking
  pace its released steering turned 0.2 degrees and ended 0.006 or 0.018 degrees off, by the
  order of the step's loops.
  `a_4x4_settled_on_its_wheels_is_straight_and_its_steering_let_go_of_stays_so` holds it: 0.0
  degrees of steering to 20 m/s.) A parked car holds on its handbrake to the bit on the flat,
  with the `brakes` block and by force, and two runs end on the same hash on a hill of ten
  percent. In `gamecraft-engine`: the block and the trail through the commands, refused by
  name, and a steering let go read back by `vehicle.inspect`. The scene `handbrake-turn` of
  `gamecraft-wasmcheck` pins it natively and in wasm: two default cars with a `steering` block
  reach 11.1 m/s in four and a half seconds at full throttle and turn at a fifth of the lock
  for a second and a half, one of them with its handbrake; it has then turned 95.5° and the
  other 46.9° (the oracle asks a lead of 30°); the plain car's steering, let go three seconds
  before, is home within 3° (it reads 0.03°); both stop by the fourteenth second; nineteen
  hashes.
- **Not modelled, and said so.** The moment comes from the pneumatic trail only: a steering
  axis that leans (caster) gives a mechanical trail no slip shrinks, which a real car leans on
  at full lock and low speed, where the tyre's own moment is small. The steering column, its
  ratio and the steering wheel are not there (a pack's force feedback reads
  `aligning_torque_nm`). A wheel the service brakes lock keeps the ellipse's sideways force.

## A vehicle's jointed bodies

A vehicle is seldom one body. A dumper's bed hinges on its chassis, a trailer is jointed to
the tractor, an excavator's boom, stick and bucket are jointed to its deck and hold what they
lift. The library carries all of that: each joint hands the weight of one body on to the next,
and the wheels of the chassis carry the sum. The wheel model has to count with the same
vehicle. Until 2026-12-21 it did not: its copy of the chassis was the chassis body alone, so a
dumper whose bed and load weighed twice its chassis had its struts, its rolling resistance and
its landing worked out for a third of the vehicle.

**The rule.** The copy of the chassis the wheel model steps is the chassis body with every
dynamic body a joint holds to it, as one rigid body: their masses, their centres of mass and
their inertias, at the poses the step left them. Everything else about the chassis body is as
it was.

**As built (2026-12-21).** What that is in the engine (`physics.rs`, `carried_of` and
`stood_carried`):

- **The walk.** From the chassis over its impulse joints that are enabled, one joint further
  each round; each body once, so a cycle ends where it closes; at most
  `ACTUATOR_CHAIN_MAX` (32) joints away. It does not enter a body that is not dynamic (a joint
  to the world holds, it carries nothing) and it ends at the chassis of another vehicle, which
  has wheels and a copy of its own. A chassis with nothing jointed to it is taken as it stands,
  to the bit, and a world without a joint makes no walk at all. The bodies are summed in the
  order of the library's handles: the same bits on every run.
- **The copy.** Its centre of mass is that of all it carries and its velocity there is the
  body's own, `v + w x r`. Its inertia is each body's about its own centre with its mass at its
  arm from the common centre. The wheels hang from the body, so their places, counted from the
  body's own centre of mass, are moved to the copy's by `Chassis::offset`. What the wheels
  give is held on the chassis body as a force at the body's own centre and the torque about
  it, the push of that force at the end of the arm included. The landing (`landing`) is lent
  to every body it carries, as one body, so that no joint feels it (since 2026-12-24; before,
  to the chassis body alone with the mass of all). The rolling resistance, the drag of a flat
  tyre and the compaction of a rut are a share of that mass and take at most what stops what a
  push on the chassis moves (*What a push moves*, below); the way the body travelled is read
  from the body's own centre, whatever a body jointed to it does. The mass the brakes stop
  (`braking_mps2`) already counted every body jointed to the chassis.
- **What stays the chassis body's own.** A spring and a damper given for each kilogram are
  scaled with the mass of the chassis body (`VehicleModel::resolve`, `check`), never with
  what is jointed to it. Their rate is the vehicle's, the one its builder gave the vehicle as
  it was built; a bed swung on a hinge with a load in it does not stiffen it. So the same mass
  bolted to the chassis is another vehicle, on springs so many times stiffer (three times, for
  the dumper below), and a test that compares the two must give the bolted one the springs of
  the hinged one.
- **Where it falls back.** A body carried whose inverse inertia has no inverse (it cannot be
  turned about some axis), or a sum that is not finite, leaves the chassis carried alone, as
  before this was built.

**What it measured** (`gamecraft-sim`'s `joint_load` test: the dumper of `ramp_climb`, 12 m³
of earth in a hinged bed, 30 t on wheels whose chassis body weighs 10.5 t, against the same
mass on the chassis alone, at the centre of mass of the whole, on the same springs).

- **Before.** Standing on the pack's tyres, the wheels carried 324 kN for a dumper that weighs
  305 with its wheels (the rear axle 241 kN against 224 with the mass bolted on), and over a
  launch on tyres let down to 120 kPa the struts read 265 kN under a dumper whose springs carry
  294. Pushed up by struts that held the whole dumper, the copy of 10.5 t accelerated at
  15 m/s², and in its frame each wheel weighed 6.8 kN more: the springs settled 28 kN under the
  tyres. The rolling resistance was 2.6 kN where 7.4 is the share of 30 t, and let go at 6 m/s
  the dumper took 13.4 s to lose a metre a second where the same mass on its chassis took 4.7.
- **After.** The tyres carry 305 kN against a dumper of 305 with its wheels, 0.3 percent from
  the same mass bolted on, axle by axle; its centre of mass stands within two centimetres of
  the bolted one's; it coasts 4.66 s against 4.67, and empty on tyres let down to 120 kPa
  4.49 against 4.49. Launched at full throttle on tyres let down to 120 kPa it gains 0.95 m/s²
  against 0.93. On the pack's own tyres nothing of it touches the ground but the tyres, and
  over a launch the pull of the wheels is the momentum the dumper gains and its rolling
  resistance to within a kilonewton: 40.7 kN of pull, 34.2 of momentum and 7.4 of rolling
  resistance (before: 40.8 and 40.6, with the 2.0 kN that is the share of 10.5 t).
- **A vehicle with nothing jointed to it steps as it did, to the bit:** the copy is `stood_of`
  of its body and every impulse is the same expression as before.

**The drive that went missing** (the open item of the ring road, `decisions.md` 2026-12-21)
was the friction of the chassis' own rear edge. With 12 m³ in the bed and the tyres let down
from 250 to 120 kPa the dumper squats 4 degrees nose-up, and the rear edge of its chassis box
rests on the ground: 23 kN standing and 16 to 44 kN over a launch. The friction of that edge
took 10 to 12 kN of what the engine pulled with, and the dumper gained what was left faster
than the bolted one only because its rolling resistance was 4.8 kN too small. That is the
geometry of the pack, not of the joint: the same mass bolted on, on the same springs, rests
on the same edge with 23 kN standing and 42 kN at most over a launch. On the pack's own tyres
the edge is 12 cm off the ground and nothing touches but the tyres.


## The parking brake (2026-12-22)

**The problem.** Spoilbank's excavator turned 13 to 20 degrees under its own swings. When the
driver got out, `release_controls` zeroed the brake and the handbrake, and a vehicle nobody
brakes does not stand still under a load that lasts: gravity on a slope, the reaction of a
house or an arm swinging on a joint above it. A tyre near a standstill answers a small slip with
less than its peak (step 2: a locked contact holds as a spring up to
`LOCKED_SLIDE_MIN_MPS`, 0.5 m/s, and slides beyond it), so the load finds a speed at which the
tyre's force balances it, and the vehicle creeps. Step 1's rest hold does not help: it holds a
body that is still to the bit, not one that was set moving. Measured before the change on the
test car of 1200 kg (`gamecraft-sim`, `tests/it/park_brake.rs`): left on a slope of ten degrees
it rolled 17.6 m in ten seconds (14.9 m as first reported, taken with the car set 0.2 m
inside the hill: *The slide of a parked vehicle*, below); under a sideways push of 1000 N a
tick at its front, a twelfth of its weight and under a tenth of its grip, it moved 0.13 m and
turned 5.7 degrees; under a house of 400 kg swinging on a ring over it, 3 to 20 cm a cycle.

**What was built.**

- **It is data.** `parking_brake` is a flag of the `brakes` block, true unless written off and
  written only when false. A vehicle without a block has none and goes as it did; a game gives
  a trailer, or a vehicle it wants to roll, a block that says `parking_brake` false.
- **It is state, and it is hashed.** The vehicles on their parking brake are a set of the
  simulation (`Sim::parking_brake`), written into the state hash under their own mark only while
  any is on, so every world where none is hashes as it did. Nothing of it is in the document.
- **The rule.** The brake comes on when the last driver leaves a vehicle that has one and stands
  still (creeps no faster than `LOCKED_SLIDE_MIN_MPS`): gets out, or is put out because its seat
  was changed under it. It stays on while a driver sits in it and holds only the brake pedal. It
  goes when the vehicle's input asks throttle, either way, or works the handbrake, whoever asks:
  the seated driver, the vehicle's own input (`sim.input` with the vehicle's id), a press. And
  `vehicle.park` sets it either way. A driver who gets out at speed leaves the vehicle rolling as
  it did: the brake is for a vehicle that was parked, not a way to stop one. A driver that goes
  down puts it on neither (2026-12-28; `physics.md`, *Seats*): from that tick its seat asks
  nothing, as an empty seat, and no brake comes for it. A vehicle nobody
  ever drove starts without it (see *Not built*).
- **The hold.** While it is on, the input the wheels take has its brake and its handbrake at
  full, and the vehicle stands on its tyres, as one with a foot on the brake does (*A braked
  tyre holds its place*, below). Until 2026-12-23 the step put a parked vehicle that crept
  under `LOCKED_SLIDE_MIN_MPS` back where it had stood, a switch that held it whole for one
  tick and let it go whole at the next; that is gone.
- **What it means in play.** A parked vehicle stays where it was left on a slope its tyres
  hold, gives by hundredths of a degree under the swing of an arm over it and comes back, and
  slides down a slope they cannot hold, on its locked wheels. A touch or a push under its grip
  winds its tyres and lets go; one over it slides the vehicle. Let go, it steps as its input
  asks.
- **Oracles** (`tests/it/park_brake.rs`; before the change in brackets). On the slope of ten
  degrees, pulled by 2044 N: under 2 cm and under 0.2 degrees in 600 ticks (17.6 m); under the
  push of 1000 N a tick: the same (0.13 m, 5.7 degrees); under the house swinging 1409 degrees:
  the same (3 to 20 cm a cycle); as built, all three 0 m and 0 degrees. A boulder of 3000 kg at
  4 m/s throws it. A push of 100 kN a tick moves it. Let go by the command, it rolls down the
  slope. With the flag off or without the block it rolls as it did. The state hash differs on
  or off and is the same again. In `gamecraft-engine` (`tests/it/park_brake.rs`): the block
  through `vehicle.add` and `vehicle.set`, refused by name; `vehicle.park` on and off, refused
  by name for a vehicle without one and for hostile parameters; the rule through
  `vehicle.enter`, `vehicle.exit` and `sim.input`; `parking_brake` and `has_parking_brake` in
  `vehicle.inspect` and `sim.state`.
- **Not built, and said so.** Nothing of it is in the document or in a saved world: a world
  that starts with vehicles nobody drove has none on, and a vehicle on a slope rolls at the start
  until a driver gets in and out, or a start script parks it with `vehicle.park`. Whether a
  world should be able to say of a vehicle that it starts parked is an open decision
  (`docs/decisions.md`).

## The slide of a parked vehicle (2026-12-22)

**The problem.** The hold of the parking brake was by speed alone: a body that crept under
`LOCKED_SLIDE_MIN_MPS` was put back where the step found it, and a step from rest never reaches
0.5 m/s. So a parked vehicle never slid, whatever the slope and the grip: a truck parked on ice
at 45 degrees stayed put. Measured on the oracles' car before the change, with its parking
brake on from before the first tick: on a slope of 61 degrees, and on ice at 28 degrees, 0 m/s
and 0 m in a second, where a locked-wheel slide makes 5.3 and 4.1 m/s.

(Since 2026-12-23 the tyres hold a parked vehicle themselves, and slide where they cannot. The
rule below decides only whether a parked vehicle may sleep: one past its tyres' grip never
does. Where it says that the step holds, read that the vehicle may rest.)

**The rule.** The brake holds a vehicle only while its locked tyres can: what pulls it along
the ground is no more than what they give (Coulomb's). The pull is what the step knows works on
the vehicle besides the ground and its own wheels: gravity on it and on all that is jointed to
it, what rests on it, and a tool's resistance over the step (`Physics::resist_at`), less what
presses into the ground; the ground is the plane each wheel stands on, by the load its wheel
carries. What the tyres give is that load times the friction
of its tyre on the ground under it, as the wheel model's curves have it
(`GripModel::on_surface` and `GripModel::friction`: the surface's share, the rain and a flat
tyre included), and on soft ground no more than the soil's shear strength; a band's road wheel
gives its load times the band's friction (*Tracks*). A wheel that carries
nothing gives nothing. So a vehicle stands on a slope under the angle whose tangent is its
tyres' friction, and slides on a steeper one, on dry ground and on ice alike. Over what the
tyres give, the step does not hold it at any speed: it slides on its locked wheels as the
handbrake slide of step 8 does, until it comes under its creep again on ground that holds it.
The rule reads what the last step read and steps no copy: f64 arithmetic in the order of the
wheels, and nothing of it in the hash.

**A tyre holds what it carries.** A vehicle set down on its wheels stands on springs that carry
nothing yet, and for the few ticks they take to take its weight the rule does not hold it on a
slope: the oracles' car creeps 3.2 cm down the slope its tyres hold before it stands still to
the bit. A vehicle parked by its driver, or by `vehicle.park`, stands on its springs already.
A push without a contact that in one tick gives it more than 0.5 m/s still moves it, as before:
the rule says whether the brake may hold, the creep whether it does this tick.

**The closed form.** A locked tyre does not slide with its peak: at a slip of -1 its force
curve keeps `sin(C atan(B))` of it, 0.64 at the default tyre's friction of 1.06 and 0.54 on
ice, which is the share a handbrake slide goes with. So the oracle's closed form is
`g (sin t - keeps mu cos t) t`: 5.31 m/s after a second on the slope of 61 degrees, where the
peak's friction gives 3.47 and a frictionless slide 8.56.

**Oracles** (`tests/it/park_brake.rs`). The car is set down on a ramp with its parking brake on
from before the first tick, level with the slope and its nose down it (a slide on four locked
wheels is steady only while the axle that leads carries the more load, and nose first downhill
that is the front: the mass stands over the slope, which loads the wheels below it; tail
first, the light end leads and swings round). The ramp's car carries its mass 0.48 m above the
ground, where a racing saloon's is: with its mass in the middle of its box, 0.87 m up, a car
tips over the axle downhill of it beyond `atan(1.3 m / 0.87 m)`, 56 degrees, and the slope over
its grip is 61. The pull is read against what the tyres give for each kilogram, with a quarter
of the weight on each wheel; before the change in brackets.

- **Under the grip**, at 0.6 of the friction's angle (27.6 degrees): the pull is half of what
  the tyres give (`tan(0.6 atan(mu)) / mu`, 0.5). It creeps 0.032 m while its springs take its
  weight, then under 2 cm and under 0.2 degrees in 600 ticks. [The same, 0 m: it was pinned
  from the tick it touched.]
- **Over the grip**, at 1.3 of the angle (60.8 degrees): the pull is 1.68 times what the tyres
  give. In its second it slid 2.53 m, nose first, on its four wheels, within 5 degrees of the
  slope, its brake still on, and went 4.898 m/s at the end of it: 8 % under the closed form's
  5.307. [0 m and 0 m/s.] It is slower than the form because its tyres wind up like springs
  over their first millimetres, and under 1 m/s their slip is read against 1 m/s.
- **On ice** at the slope dry ground holds (friction 0.10: the pull is five times what the ice
  gives): 1.97 m and 3.863 m/s in the second, 5 % under the form's 4.062. [0 and 0.] Off the
  foot of the ramp it stopped on the dry ground 130 ticks later, 3.8 m below, and was held
  where it stopped.
- **The rule on its own** (`locked_tyres_hold`, in `physics.rs`): held under the friction's
  angle and just under it on dry ground, on gravel and on ice, let go just over it; two wheels
  on ice and two on dry ground give what the four give together; a wheel that carries nothing
  gives nothing (on ten degrees, tyres of 0.2 hold a car on four wheels and not on three); a
  push along the ground pulls with gravity and one into the ground does not; where no wheel
  carries anything the body's own up stands for the ground; what is not finite holds nothing.

## A braked tyre holds its place (2026-12-23)

**The problem.** A heavy vehicle on its brakes did not stand still. A machine of 28 t on four
tyres, its belly clear of the ground, on a slope of ten degrees with its pedals held, rocked by
6 to 13 mm for as long as it was watched and went 43 mm down the slope in a minute (109 mm
across twenty degrees); a truck of 12 t went 36 mm; a car of 1.2 t stood. The parking brake
hid it by putting the vehicle back at every tick, which had faults of its own: a truck parked
on a slope a fifth over its grip never slid, because the hold caught it in the first ticks, on
springs that were still bouncing, and kept it there.

**The cause, by trace.** The wheels did not turn (their spin was zero to the bit) and the
vehicle swung along the ground at 10 to 11 Hz, which is the machine on the springs of its four
tyres' stored slip: `sqrt(k / m)`, with `k = slip_stiffness x load /
LONGITUDINAL_RELAXATION_M`, 27 MN/m a tyre. Two things did it:

- **The spring was stepped from the start of each substep.** Its force came from the slip
  stored at the start and the slip was wound with the velocity at the start: the forward Euler
  step, which gives a spring energy at each step. It is still only while the tyre's damping
  takes more: `SLIP_DAMPING_N_S_PER_M > k h`. Over four stiffnesses and three counts of
  substeps the machine came to rest wherever `k h` was 7200 N s/m or less and rocked for ever
  wherever it was 14 300 or more; the damping is 10 000. The truck is over it (12 300), the car
  under it (2500). `k` grows with the load, so every heavy vehicle was over it.
- **A held tyre forgot its place.** The stored slip relaxed by how far the contact moved, as a
  rolling tyre's does. A tyre that rolls lays fresh rubber; one that is held stands on the
  same rubber, and rocking there made it forget, each swing a little further down the slope.

**What was built** (`vehicle_dynamics.rs`). One law for every wheel, by how much its brake holds
it (`held_share`): 1 for a rim and a contact that stand still, nothing for a rim that turns at
`LOCKED_RIM_SHARE` of its contact's speed or a contact that slides at `LOCKED_SLIDE_MIN_MPS`,
smooth steps between. The second is the step by which the slide of a locked wheel sets in, so
what is not yet a slide is held and nothing falls between the two.

- **Its spring and its damping are those of the end of the substep** (`hold_back`): the
  backward step, six equations for the body with all its held tyres at once, stable at any
  stiffness and any count of substeps. The slip is wound with the velocity that moved the body.
- **It forgets only where it slides** (`held_renewal`): up to `HELD_STICKS_SHARE` of what it can
  store, both directions together, it keeps its slip; from there to the limit it passes to a
  slide. This is the elasto-plastic friction of Dupont, Hayward, Armstrong and Altpeter (2002),
  made so that a load that shakes does not walk a contact.
- **It remembers its place from tick to tick** (`Dynamics::place`). The copy of the chassis
  knows nothing of the drive of a joint or of a push, so the body ends a tick elsewhere than
  the copy did: under a house of 5 t swinging on its ring an undercarriage turned by a few
  thousandths of a degree a tick while its tyres believed they stood. What the body moved
  besides is wound into the held tyres at the next tick. The place is state: it is in the
  state hash under a mark of its own, only while a brake holds a tyre, and goes with the
  wheels' state everywhere. A miss under `PLACE_STILL_MPS` is a body at rest and winds nothing.
- **A wheel nothing brakes is stepped as ever, to the bit**, and so is a braked wheel that
  rolls and a locked one that slides at 0.5 m/s or more: a vehicle that brakes at speed goes
  as it did until it comes to a stand. A band's road wheel keeps its own law (*Tracks*).

**Oracles** (`tests/it/brake_hold.rs`), each asserting that the ground touches nothing but the
tyres. The car, the truck and the machine, along and across 5, 10 and 20 degrees, on the
parking brake and on the pedals: after two seconds of settling none moves a millimetre in a
minute (the machine 0.55 mm, the end of its bounce; the others under 0.01 mm), in the last five
seconds none moves a micrometre, and on the parking brake each sleeps. At a friction of 0.3 on
twenty degrees all three slide at the closed form's acceleration within 2 %. An undercarriage
under a mass of 5 t on a ring driven with 150 kN m turns by 0.011 degrees and comes back to
within 0.001, on the flat and across five degrees, and is never held for one tick and let go
at the next.

**What it left open.** The copy reckoned with everything a joint holds as one rigid body
(*A vehicle's jointed bodies*): a turn of the undercarriage alone was stopped as if the house
turned with it. That is mended (*What a push moves*, next). It was also held to be why a
machine of 25 t with a full bucket was thrown off its tyres; it is not. With 2.25 t in the
bucket (1.5 m³ of spoil) and the arm stretched out the rear axle carries a tenth of the
machine, so let down onto its tyres it tips over its front axle, as it should; what threw it
was the ground under its bucket (`design/physics.md`, *Tools on bodies*, what the ground gives
back). Stepped without all that is jointed to it the copy is far worse: the same machine,
standing on its tyres, is thrown 5 to 157 m.

## What a push moves (2026-12-24)

**The problem.** A parked machine that swung a full bucket shook under it. An undercarriage of
12 t under a house, an arm and a bucket of 15.5 t turned one way and the other at every tick,
by up to 0.79 rad/s, and the slewing ring's push went from one end of its limit to the other
with it: 219 to 299 times in 300 ticks.

**The cause.** The copy was the chassis and all its joints hold as one rigid body, so its held
tyres were given the push that stops all of it. A ring lets the house turn by itself: the push
met the undercarriage alone, which weighs a small part of the whole about the upright, and
threw it the other way.

**The rule.** The tyres *carry* everything the joints hold. What their forces *move* is what
the chassis feels of it: its own inertia, and of every body behind a joint only what the joint
holds. That is the articulated-body inertia of the tree of bodies (Featherstone, 2008), worked
out at every tick from the poses (`chain.rs`), about the common centre of mass.

**As built** (`physics.rs`: `felt_of`, `gives_of`; `vehicle_dynamics.rs`: `Gives`):

- **The answer.** Every freedom gives way, driven or not: a drive gives no more than its limit,
  and only as it is told. Of joints that close a loop the first way to a body counts. A chassis
  whose joints all hold fast, and one with nothing jointed to it, steps by the same
  expressions as before; the latter to the bit.
- **How it goes without its wheels.** That is what it did in the last step less what its wheels
  gave it then, by the same answer (`Went`). The weight behind the joints, what the drives push
  with, the ends of the limits and the bodies' own touch are all in it, one tick behind. A
  machine at rest stays at rest, on a slope too.
- **The state.** `Went` is state: four vectors for a chassis that feels something give way,
  in the state hash under a mark of their own, in every copy of a simulation (a snapshot, a
  turn taken back) and rebuilt by the replay that loads a save. It is forgotten where the
  chassis is put at rest somewhere else.
- **The held tyres** (`hold_back`) and the substeps of the copy use that answer, and so do the
  pushes that may take no more than what stops the chassis (rolling, a flat, a rut).

**Oracles.** `chain.rs`: a disc on a free ring adds nothing to the turn of what carries it and
all its mass to its rise; locked, both. `tests/it/ring.rs`: the excavator of 25 t, its belly
clear in every swing, parked, a swing of 88 degrees there and back with 2.25 t in the bucket.
Its push never goes from one end of its limit to the other after the swing, and every joint
rests within 0.03 degrees of its order (before: 5.3). How the ring stops is the actuators' part
(`design/physics.md`, *Actuators*).

**What is honest and stays.** With the arm held out a wheel lifts in the swing, and as the ring
stops the machine rocks back under its arm. The ring then goes 2.8 to 3.9 degrees past its
order while its drive gives all it has. On a machine nothing brakes the undercarriage rocks
slowly on its free tyres after the swing, a second and a half to and fro, and the ring holds
against it within 0.11 degrees, for some of the time with most of its limit. Neither is hidden
by a margin: a wider one would make every swing slower.

## A resting load

Most of what a vehicle carries is not jointed to it. A crate stands in a truck's bed, a loose
body lies on a flatbed, a log leans on a trailer's stakes: each is held by its weight and its
friction alone. The library carries such a body on the vehicle through their contacts, so
the chassis body feels it; the wheel model's copy of the chassis did not. Until 2026-12-22 the
copy was pushed by its struts and pulled by its own weight and nothing else, so its struts
held the truck while the truck held the crate: they did not sink under the load, the tyres
did not carry it, and what the copy's springs settled to was the empty truck's.

**The rule.** The copy is pushed by what rests on it as its own body is: the force of the
contacts between the vehicle's bodies and the dynamic bodies that touch them, at the points
where they touch. A real truck is loaded that way: the bed takes the crate's weight where it
stands, the frame hands it on to the springs, and each axle takes its share by the lever.

**As built (2026-12-22)** (`physics.rs`, `Physics::resting_on`; `vehicle_dynamics.rs`,
`Chassis::load` and `Chassis::load_torque`):

- **What counts.** The contacts of every collider of the vehicle's bodies (the chassis and all
  it carries by joints, *A vehicle's jointed bodies*) with a dynamic body that is not one of
  them. The ground, fixed bodies and characters (whose bodies the engine moves itself) are
  not loads; a body that a joint holds is carried as mass, not as a load. Another vehicle
  that touches it, or a machine that pushes it, is a load like any other body: the copy
  feels what the body feels.
- **What the library gives.** For each contact point the normal impulse of the whole step,
  over its substeps; for each manifold the friction impulse of its last substep, in the
  world (the engine's world solves the library's simplified friction: one friction
  constraint and a twist per manifold). The step's friction is that one scaled as the step's
  normal impulse is to that of its last substep, at most `SUBSTEPS` times it, which in a
  steady state is exactly the step's. Both act at the point the normal impulses weigh to. The
  twist (a turn about the contact's normal) is left out: it does not load a strut.
- **The copy.** The sum is a force on the copy and its moment about the copy's centre of
  mass, held over the tick as its weight is: in every substep, in the frame its wheels are
  stepped in, and in the library's landing (`library_landing`), since the library's body is
  pushed by the same contacts. What the wheels give back to the body is still only what the
  wheels gave; the load reaches the body through its contacts, as it always did. It is the
  last step's contact, one tick behind, as every reading of the contacts is.
- **The tyres roll under it.** The rolling resistance, the drag of a flat tyre and the
  compaction of a rut count the weight of the load (its force along gravity, as mass) with
  the vehicle's: the tyres carry it. A force that lifts weighs nothing.
- **Bounded and the same on every run.** At most `RESTING_MANIFOLDS_MAX` (256) manifolds a
  vehicle a tick; they are summed in the order of their colliders' handles. A manifold whose
  numbers are not finite is left out, and a sum that is not finite is no load. A copy given a
  load that is not finite is refused, as one with a position that is not.
- **Nothing hidden.** `VehicleState::load_n` (and so `vehicle.inspect`) says what rested on the
  vehicle in the last step.
- **A vehicle that carries nothing steps as it did, to the bit.** The load is added only when
  there is one.

**What it measured** (`gamecraft-sim`'s `bed_load` test: a flatbed of 6 t on four struts of
180 kN/m, tyres at 500 kPa, and a loose box of 2 t on its deck, friction 0.8).

- **Before** (the same engine with the load left out of the copy). The struts did sink, by
  27.2 mm as the closed form says: the copy starts each tick where the body is, and the body
  sank under the crate. But they did not hold it the way the copy took them to: pushed up
  by struts that held 2 t more than it weighed, the copy rose in every tick, and the tyres
  read 83.7 kN for a flatbed that weighs 82.4 with its wheels and its load (1.6 percent
  over). Set 2 m behind the middle the load put 19.4 kN on the rear axle where the lever
  gives 17.7 (9.6 percent over) and 1.6 on the front where it gives 2.0. The tyres rolled
  under the truck alone: with a rolling resistance of 0.08 the laden flatbed took 8.95 s to
  coast from 10 to 5 m/s where its mass and its weight give 6.69 (the empty one 6.82 against
  6.80). The copy read no load.
- **After.** The tyres read 82.40 kN against 82.40; each strut sags 27.3 mm against 27.2;
  the rear axle takes 17.9 kN against 17.7 and the front 1.7 against 2.0 (a tenth of the
  load); the laden flatbed coasts 6.72 s against 6.69; the copy reads 19 620 N down, the
  load's weight, and less than a newton across. Lifted off, the struts stand within
  0.03 mm of where they stood empty.
- **What did not change.** The brakes are a force, so the library stopped the whole mass
  before as after: from 10 m/s the laden flatbed stops in 16.8 m against 16.7 (the empty one
  12.9 against 12.8), and the load, on a deck with a friction of 0.8, slides 1.6 cm under
  3 m/s². Within a tick the copy now leans into the stop with the load's friction on the
  deck as the body does.

## Righting

Built 2026-12-24 (`gamecraft-sim`'s `righting.rs`, the command `vehicle.right`). A machine that
goes over stays over: no pedal and no actuator of an excavator on its back gets it on its tracks
again. A person calls a crane; a game says what that costs (AGENTS.md rule 16), and the engine
sets the machine down.

- **Why a command of its own.** `body.teleport` with `still` is the reset of a car
  (`examples/ridgeback-run`). It moves one body, so an arm or a trailer on a joint stays where it
  was and is torn after it, and the caller must know the ground's height and slope. Both are the
  same for every machine.
- **Where.** Over its centre of mass, or on the nearest of eight places on rings 1.5 m apart, up
  to 6 m off. A place will do when every wheel has ground under it (the terrain, or a fixed solid
  under the machine), the slope is at most 20 degrees, and neither the vehicle nor what hangs from
  it overlaps anything it collides with.
- **How it stands.** Along the plane that fits the ground under its wheels best, every wheel just
  over its ground with its spring at full length: it settles on its springs by its own sag.
- **What hangs from it** stands as its joint was made, 0 of its angle or its offset, and its
  actuator holds it there: a pose the world's author gave it, where the pose it fell in may be
  under the ground.
- **At rest**, as after a `still` teleport, and on its parking brake when it has one.

## Tracks: a band over road wheels

Step 1, built 2026-12-22 (`gamecraft-world`: the `tracks` block of the vehicle, `vehicle_tracks.rs` and its limits; `gamecraft-sim`: `tracks.rs`, the band's law, `BandModel` in `vehicle_dynamics.rs` and the skid steering in the adapter's `feed`; `gamecraft-engine`'s `vehicle.add`, `vehicle.set` and `vehicle.inspect`). Two users asked for it: Spoilbank's excavator, faked as four stiff wheels, and the sandbox's tanks (AGENTS.md rule 16: a mechanism of the engine). All of it is clean room, from Wong (*Theory of Ground Vehicles*, 2008: chapter 1 on the mechanics of a band, chapter 2 on terramechanics, chapter 6 on the steering of tracked vehicles) and from our own measurements. What was built, and why:

- **The block.** `tracks: {left, right}`, a band a side. A band names its road wheels by their places in `wheels` (each on one band only, none with a tyre of its own), and has a length, a width, the radius of its sprocket and three numbers of grip. A road wheel steers for no one, and for a `drivetrain` block each band is one locked axle: the sprocket drives the whole band, and the band drives all its road wheels together.
- **Contact.** Each road wheel is a contact station of its band, cast as a tyre-less wheel is: a ray of its rest length and its radius, a spring and a damper. It carries its share of the weight through the band. The band's pressure on the ground is what it carried over its length times its width, `W / (2 L b)`: 70 kPa for 30 t on two bands of 4.2 x 0.5 m, where a car tyre puts 220 kPa. `vehicle.inspect` reads it a side (`bands`). On loose soil a station is today a tyre-less wheel, which takes no sinkage and no rut (*Step 4*): a tracked vehicle crosses loose ground as if it were firm, until the soil takes a band's flat contact (*What is not here yet*).
- **The grip law is the band's own, simpler than a tyre's.** A tyre's law is built around a rolling carcass: a slip ratio and a slip angle, wound off over a relaxation length of decimetres, curves with a shape and a curvature, load sensitivity and a pneumatic trail. A band is a belt laid flat on the ground, and it is not right for it: with a tyre's relaxation the stations forget a sideways deflection within a fifth of a metre, and two four-metre bands yield more than a degree under half the moment they resist, where an undercarriage under a swing does not visibly pivot. The terramechanics gives a band's law directly (Wong 2008, chapters 2 and 6; Bekker 1956, 1969): the shear stress under a point of the band rises with its shear displacement `j` along the curve of Janosi and Hanamoto, `tau = tau_max (1 - e^(-j / K))`, until the ground shears at its full friction. As built:
  - **Coulomb friction on the load.** The most a station gives in any direction is `peak_friction` (0.8) times its load, scaled by the surface and the rain as a tyre's is.
  - **A shear displacement.** A station keeps how far its band has slid over the ground along and across it, in metres. In adhesion its force is the friction times its share of the displacement, against it: the share is the curve above, averaged over a contact the length of the displacement (`1 - (1 - e^(-x)) / x` with `x = j / K`), which is 95 percent at [`ADHESION_SHEAR`] 20 displacements and slides from twice that. `K` is the band's `shear_m`, 2 mm by default. The displacement is wound by the sliding velocity and renews as the band rolls, over `relaxation_length_m` (0.3 m): rolling at a steady slip `kappa` a station stores `kappa` times that length, which is Wong's thrust-slip law of a band. On firm ground the displacement is a spring of millimetres: that is what holds an undercarriage under a moment.
  - **Wound by the velocity that moved it.** A band station's shear is wound after each substep of the body's copy, from the velocity that carried the body through it. (A tyre's is wound from the substep's start, as it always was.) With a start-of-substep velocity a band the brakes hold wound more one way than it unwound the other, and walked.
  - **Renewed by the sprocket, not by the ground.** The shear renews as the sprocket lays fresh band under the station, at the sprocket's surface speed. A braked band slides on the same ground the whole way, and what it has wound stays wound.
  - **Sliding.** Past the adhesion the band slides: its force is the whole friction against the way the station slides, blended smoothly between one adhesion displacement and twice it, so a band that is sliding turns its force about at once when the slide reverses. The adhesion's own force is capped at the friction, and the two are weighed so the resultant never is over it.
  - **Combined slip.** The two directions share one displacement and one friction: a station driven hard has no grip left sideways. So a tracked vehicle turns more easily once it moves, and a pivot by the bands' own thrust starts from three quarters of the moment an outside one would need (*As built*).
  - **Damped twenty times a tyre's slip.** In adhesion a station gives a viscous share of its force with the sliding velocity, [`BAND_SLIP_DAMPING_SHARE`] 20 times a tyre's, never over its friction. A belt over its road wheels and its grousers in the ground lose more to a sliding velocity than a rolling carcass winds off, and with it the shear settles in a few ticks where a tyre's rings for a quarter of a second.
  - **The fence is the spring's.** A band whose shear spring is too soft for the vehicle's `wheel_substeps` is refused naming `tracks.<side>.shear_m`, the nearest value that stands and the substeps that would do, as a strut too stiff is. The tyre's slip-spring fence does not read a band's road wheels: their spring is the band's.
- **Steering is skid steering, a speed difference between the bands.** Without a `drivetrain` the steering takes the inner band's share of the engine's force to `1 - 2 x |steer|` of the outer's (the left band inner turning left, the right turning right). At half a steer the inner band is undriven, from there it is driven backwards, and at a full steer the two bands counter-drive and the vehicle pivots about its centre, as a tank's or a skid-steer loader's does. With a `drivetrain` the engine's torque is the drivetrain's to share, and the steering holds the inner band with the service brake instead, by the steer's share: a steering brake. Chosen over a steering brake alone: a 30 t vehicle on a gauge of 2.5 m with bands 4.2 m long cannot turn about a braked band on dry ground at all, it needs 188 kN of thrust a band and its grip gives 118 (below), and every machine that pivots in place counter-drives its bands.
- **The brakes act on the sprockets.** `brake_force_n`, a `brakes` block's torque and the handbrake hold the band's turn as they hold a wheel's, and a braked band keeps what it has wound: the band slides as a whole, along the ground and across it, within its friction.

### As built

The oracles of `gamecraft-sim`'s `tests/it/tracks.rs`, each with its closed form, on a 30 t box over two bands of five road wheels a pitch apart (4.2 m long, 0.5 m wide, a gauge of 2.5 m, a sprocket of 0.3 m, `mu` 0.8, an engine of 176 kN):

1. **Ground pressure.** Standing, the ten stations carry the weight within a percent, each band half, and every station reads `W / (2 L b)`, 70.1 kPa.
2. **No pivot under a moment below the resistance.** With a uniform pressure two bands resist a turning moment with `mu W L / 4` (each element of band slides sideways at its full friction: `2 x p b x L^2 / 8` over `p = W / (2 L b)`), 247 kN.m here; five stations a side give 96 percent of it. A machine makes such a moment with its bands, driven against each other, and that is how it is applied: each band pushes with `F` along the ground, a couple `F B`. A station's thrust and its scrubbing share its friction, so the pivot starts lower than the closed form: with `f = F / 5` the thrust of a station, the ten stations hold `10.08 m x sqrt((mu n)^2 - f^2)` across, and `F B` passes it at `F` = 73.9 kN, **75 percent** of `mu W L / 4`. Measured: at half the vehicle turns 0.16 degrees and does not move; it gives in its shear as the moment grows, 0.26 degrees at 60 percent, 0.39 at two thirds, 0.5 at 70, 0.8 at 75, and stands still; at 80 it pivots, 55 degrees in five seconds; at full throttle (89 percent) it pivots about its centre, which stays within 2 cm.
3. **Straight line.** Equal sprocket speeds drive straight: 50 m in under 0.5 degrees.
4. **A skid turn.** From rest, half a steer (the inner band undriven) does not turn the vehicle on dry ground: to come round about a band that rolls freely takes `mu W (B + L / 4) / B` of thrust a band, 188 kN here, beyond the 118 kN of its grip; only the counter-driven pivot does. At speed it turns: after a second at full throttle (7.8 m/s), half a steer turns it towards the slowed band at **half** the kinematic rate of the two sprocket speeds, `(v_right - v_left) / B`: the other half the bands scrub sideways as they come round, 50 percent measured in both seconds of the turn (49 and 50). A full steer at speed counter-drives the inner band under a vehicle that is still moving fast, and it spins backwards: that input is for a crawl, as on a real machine.
5. **Climb and stop.** A 30 degree slope pulls `W sin 30` = 147 kN, the rolling resistance another 4 kN. The engine gives 176 kN and a band's grip is what the surface leaves of `mu W cos 30 / 2`: 102 kN on the ground's own surface, 204 kN for the two, so it climbs at `(176 - 151) kN` over 30 t, 0.8 m/s2 (measured 0.78), both bands laying 3 percent faster than the ground; let go from the brake it first slides back a metre and a half before its thrust is whole. On gravel (0.6 of the grip, 123 kN, and 0.48 against the slope's tan 30 of 0.58) the bands spin and it slides down instead of climbing. On a 20 degree slope the brakes hold the bands (`mu W` = 235 kN against a pull of 101 kN), and the vehicle walks down at 7 mm/s all the same: the same lag of the tick as below, not the bands.
6. **Determinism.** Two runs give the same hash tick by tick, and `gamecraft-wasmcheck`'s `tracked-turn` (a pivot from rest, a stop, a straight run, a turn at half a steer and a stop) is pinned natively and the same in wasm.

### What is not here yet

- **A moment put on the body from outside is seen a tick late.** The physics steps the body under the library before the wheels' step makes its copy, so what the body takes between or during those steps (a yaw impulse, a joint's torque, the pull of a slope) turns or moves it for one tick before its wheels answer: a train of yaw impulses of half the resisting moment turns the tracked vehicle 13.9 degrees in ten seconds, and the same box on tyres 13.5, whatever the grip; a braked vehicle walks down a 20 degree slope at `F dt / m` a second. The band law holds: its copy's shear stands at the deflection of the mean moment. Until the wheels' step sees what the body took in the step (the body stepped after the wheels' copy, or the external force carried into it), an excavator's arm swinging on its undercarriage pivots it by that lag and not by its bands; `an_external_yaw_kick_...` in `tests/it/tracks.rs` is that oracle, ignored until it is. It moves every wheeled hash, so it is its own change.
- **A top speed for the sprocket.** Without a `drivetrain` the engine is a force, and a band whose grip falls under it (on gravel, in the air, under a full steer at speed) spins up to the rim's cap like a wheel on ice does. A real sprocket is held by its engine's top speed.
- **A steering unit for a `drivetrain`.** With a drivetrain the steering is a brake on the inner band, which turns a vehicle at speed and cannot pivot it in place on dry ground (above). A double differential or a hydrostatic split, as a tank has, is the missing mechanism.
- **Loose soil.** A band's road wheel is a tyre-less wheel, and step 4 gives a tyre-less wheel no sinkage and no rut: a tracked vehicle crosses loose ground as if it were firm, with its whole grip. What a band should do is clear and is not built: the ground carries its pressure `W / (2 L b)` over its share of the band, sinks `(p / k')^(1 / n)` (the flattened tyre's branch of step 4's relation), and its rut is pressed and paid over the band's width. With 70 kPa against a tyre's 220 that is where tracks earn their keep; it needs its own oracle and care with the ruts a band of five stations leaves.

## Later

- **Bodies that deform** (`soft-body-vehicles.md`). A vehicle body as a mesh of masses and beams that bend and break,
  stepped at a few kilohertz, with the visible mesh skinned to it. Costly (a few thousand nodes
  per vehicle), and hard in the browser and with many players. First a spike that measures how
  many nodes a tick can afford natively and in wasm; a cheaper middle road is damage that
  deforms the visible mesh on impact while the driving stays rigid.
- **Tracks, the rest of it**: loose soil for a band's flat contact, a steering unit in the
  `drivetrain` for the two bands, the sprocket's top speed, and the moment a jointed arm puts
  on the undercarriage seen by the wheels' step (*Tracks*, *What is not here yet*).
- **Trailers** (a joint from step 7), **boats and aircraft** (their own forces on a body).

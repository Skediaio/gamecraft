# Vehicle dynamics: suspension, tyres, drivetrain and soft ground

Status: target design (2026-12-05). Nothing here is built yet beyond M4 step 8 (`physics.md`,
*Vehicles*): a vehicle today rides Rapier's ray-cast controller, a tyre is a spring along the
axle without a slip curve, the suspension is capped at a stiffness of 2000 and a damping of 100
because the impulse scheme rings above them, and the engine is one force. This document is the
plan to make a vehicle drive like the real thing: springs and dampers with real numbers, tyres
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
  ray-cast vehicle controller is retired once the new model passes every old oracle.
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
- **The spring and the damper.** Per wheel: `spring_n_per_m`, `rest_length_m`,
  `travel_m` (compression and extension limits), `bump_n_s_per_m` and `rebound_n_s_per_m`
  (separate damping each way, as real dampers have), and a bump stop: a stiff progressive
  spring over the last `bump_stop_m` of travel, so a hard landing ends on rubber, not in a
  numerical explosion. An anti-roll bar per axle (`anti_roll_n_per_m`) couples the two wheels'
  travel.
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
  steering is data for a pack's force feedback.
- **Grip per surface.** The terrain's materials and the solids' materials already name what
  they are made of (the step sounds use them). A surface table maps each to a friction
  multiplier and a rolling resistance (asphalt, concrete, gravel, grass, mud, sand, snow, ice),
  data of the world with named defaults. Wet surfaces from the weather multiply them.
- **Oracles.** A steady circle at constant speed gives the lateral acceleration the tyre's peak
  friction allows (within a few per cent), and the car under- or oversteers as its axle loads
  and tyres say; a straight stop on asphalt from 20 m/s takes `v^2 / (2 mu g)` plus the
  build-up; on ice the same stop is about eight times longer; a handbrake turn rotates the car;
  a wheel spun on ice reports a slip ratio near one.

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

## Step 5: a game that shows it

An example game of the engine's own design built on steps 1 to 4: a short off-road or rally
course with a goal, a timer and a score, menus and the controls shown, held to the definition of
done of every example (`roadmap.md`, *What done means for an example*).

## Later

- **Bodies that deform** (`soft-body-vehicles.md`). A vehicle body as a mesh of masses and beams that bend and break,
  stepped at a few kilohertz, with the visible mesh skinned to it. Costly (a few thousand nodes
  per vehicle), and hard in the browser and with many players. First a spike that measures how
  many nodes a tick can afford natively and in wasm; a cheaper middle road is damage that
  deforms the visible mesh on impact while the driving stays rigid.
- **Tracks** (a tracked vehicle as many road wheels and a band), **trailers** (a joint from
  step 7), **boats and aircraft** (their own forces on a body).

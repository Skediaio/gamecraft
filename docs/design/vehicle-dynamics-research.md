# Vehicle dynamics: the reference behind the design

Status: research (2026-12-05). This is the reference behind `vehicle-dynamics.md`, steps 1 to 4:
per topic the method, its formulas, typical values, what is stable at the wheel substep and what
goes wrong. Nothing here is built. What exists today is the rigid vehicle of M4 step 8 on the
library's ray-cast controller (`physics.md`, *Vehicles*); `vehicle-dynamics.md` is the target
design these notes feed, and where the two differ the design decides. Bodies that deform are
`soft-body-vehicles.md`.

Clean room (AGENTS.md rule 14): every model is taken from the textbooks, papers and standards
listed under *Sources*. No data of a product, no file format and no code of another engine is
used. Numbers carry a mark:

- **[P]** published: the source named beside it states the number;
- **[D]** derived here from a formula and stated inputs;
- **[E]** own estimate, with its reasoning, an order of magnitude to start from.

A number marked [P] is to be read once more in the book or paper before it becomes a named
default; *Uncertain* at the end lists what was not confirmed.

Units are SI throughout (rule 8): N/m, N s/m, Pa, kg, m, rad inside the maths, degrees at the
command surface. All of it is `f64` with transcendental functions through
`gamecraft_math::Portable` (`psin`, `pcos`, `ptan`, `patan`, `patan2`, `pexp`, and `ppowf` for
`z^n` and for roots); `sqrt` is exact and needs no wrapper. Nothing needs a thread.

## 0. The step, and what is stable in it

The tick is 1/60 s. The wheels run `wheel_substeps` inside it (default 8), so the substep is
`h = 1/480 s`. A rate must divide the tick: 480 Hz, not 500.

One mass `m` on a spring `k` with a damper `c`, `ω = sqrt(k/m)`:

- **Forward Euler** (position and velocity both from the old state) is unstable for an undamped
  spring at every step, and needs `h < 2 ζ/ω` with damping. It is not used.
- **Symplectic Euler** (velocity from the old position and old velocity, then position from the
  new velocity) is stable while

  ```
  (ω h)^2 + 2 c h / m < 4
  ```

  At `h = 1/480 s` that is `k/m < 921 600 s^-2` without damping, and `c/m < 960 s^-1` without a
  spring. The damper has a limit of its own: a 6000 N s/m damper on a 5 kg carrier (`c h / m =
  2.5`) is past it with no spring at all.
- **Linearly implicit** (the force linearised in the new velocity):

  ```
  v' = (v + h (F_ext - k x) / m) / (1 + h c / m + h^2 k / m)
  x' = x + h v'
  ```

  is stable for every `k`, `c` and `h`. It adds numerical damping of about `ζ = ω h / 2` to the
  mode it treats, which is welcome on a stop and unwelcome on a spring whose decay is an oracle.

What follows for a wheel at 480 Hz [D]:

| Pair | `(ω h)^2` | `c h / m` | Symplectic Euler |
|---|---|---|---|
| spring 25 kN/m and tyre 250 kN/m on a 35 kg wheel | 0.034 | – | stable, accurate |
| damper 3000 N s/m on a 35 kg wheel | – | 0.18 | stable |
| bump stop 1 MN/m on a 35 kg wheel | 0.12 | – | stable, rings |
| rim stop 5 MN/m on a 10 kg wheel | 2.2 | – | stable, far from accurate |
| damper 6000 N s/m on a 5 kg wheel | – | 2.5 | unstable |
| any of them against a 300 kg corner of the chassis | below 0.08 | below 0.03 | stable |

So the scheme of step 1 (*For step 1*) takes every damper implicitly, every stop implicitly in
its stiffness, and the suspension spring and the tyre spring symplectically, with a check at the
command surface that refuses a wheel whose springs alone exceed a named bound.

The first-order states have their own limit: a state that decays at rate `λ` is stable under an
explicit step while `λ h < 2`. Wheel spin against the tyre's slip stiffness breaks it at low
speed (§2.6); the chassis against the same stiffness does not, once the slip denominators have a
floor.

At 60 Hz, the rate of the chassis' own step, the wheel's own mode is already at `(ω H)^2 = 2.2`
(the first row), the stops are past the bound, and the chassis against the tyres' slip stiffness
is unstable below about 2 m/s. That is why the chassis is integrated inside the wheel substeps,
not held over them (*For step 1*).

## 1. The tyre as a spring of air

### 1.1 Method

The tyre is a spring in series with the suspension spring, with the wheel's mass between them.
For belted radial tyres the radial stiffness is close to linear in the inflation pressure
(Rhyne 2005; restated in Gent & Walter 2006). In SI units:

```
K_z = 2.75 p sqrt(W D) + 33.8e3        [N/m; p in Pa, W and D in m]
W   = (1.03 - 0.004 AR) S              tread width from section width S and aspect ratio AR [%]
D   = D_rim + 2 S AR / 100             overall diameter
```

The first term is the air, the second the carcass at zero pressure. The published form is in
kilograms-force per millimetre, `0.00028 P sqrt(W D) + 3.45` with `P` in kPa and lengths in mm;
the conversion gives the constants above [D]. The source reports a fit within about 10 % over
passenger and light-truck radials [P].

This is the design's "pressure over the patch plus a carcass term" in closed form:

```
F_z = K_z δ (+ k2 δ^2)                 δ the radial deflection; k2 optional, default 0
A   = 2.75 sqrt(W D) δ                 the patch area carrying the air's share at pressure p  [D]
p_c = 33.8e3 / (2.75 sqrt(W D))        the carcass' share as a pressure on the patch  [D]
```

`A` and `p_c` follow if the contact pressure is the inflation pressure plus a carcass pressure;
they are what the soil model of §4 needs. Real load-deflection curves stiffen a little with
load; `k2` is there for a pack that has a measured curve.

### 1.2 Typical values

From the formula [D]; sizes are standard designations, not products.

| Class | Size | p (kPa) | W (m) | D (m) | K_z (kN/m) | section height (mm) |
|---|---|---|---|---|---|---|
| passenger | 205/60R15 | 220 | 0.162 | 0.627 | 226 | 123 |
| passenger, low profile | 255/40R17 | 220 | 0.222 | 0.636 | 261 | 102 |
| light truck, road pressure | 265/75R16 | 350 | 0.193 | 0.804 | 413 | 199 |
| light truck, aired down | 265/75R16 | 100 | 0.193 | 0.804 | 142 | 199 |
| heavy truck | 385/65R22.5 | 800 | 0.296 | 1.072 | 1270 | 250 |

- The heavy-truck row is outside the range the fit is known for; radial stiffnesses quoted for
  such tyres are commonly lower, 0.8 to 1.0 MN/m [E]. Take the formula as an upper estimate
  there.
- Deflection under the rated load is roughly a fifth of the section height [E]: 6 kN on the
  first row is 27 mm of 123.
- Tyre damping is small: 50 to 500 N s/m for a car tyre [E], often taken as zero in quarter-car
  work. It is data, and it sits inside the bound of §0 for any wheel mass above a kilogram.
- Wheel and tyre together: 15 to 25 kg for a car, 30 to 45 kg for a light truck, above 100 kg
  for a heavy off-road wheel [E].

### 1.3 The rim

The tyre can deflect by its sidewall less the rim's flange and the folded carcass:

```
δ_rim = rim_strike_fraction × tyre_sidewall_m          fraction 0.8 as a named default  [E]
```

Past `δ_rim` the load goes to the rim through a stiff stop, 10 to 30 times `K_z` [E], and a
counter of rim strikes goes up once per entry. No public load table for bottoming was found;
the stop is a design choice, not a measurement. The tyre's curve should stiffen over the last
part before `δ_rim` (the `k2` term or a short progressive zone) so the rim is not a step in
force.

A stop is a spring: **it must carry a vehicle at rest.** A rule that limits a stop's force to
what reverses the relative velocity in one step (`F <= m |v| / h`) is right for friction, which
opposes motion, and wrong here: at rest it gives no force and the vehicle falls through. Only a
stop's own damping may be limited that way; its stiffness is made safe by the implicit update.

### 1.4 Pitfalls

- A flat tyre keeps the carcass term, so `K_z` never reaches zero; pressure is validated to a
  range that starts at zero, not below.
- Changing the pressure while playing changes `K_z` at once; the deflection follows from the
  wheel's position in the next substeps. Nothing is accumulated.
- The tyre force is one-sided: zero when the wheel is off the ground, never negative.
- `sqrt(W D)` needs `W > 0` and `D > 0`: validated ranges on width, sidewall and radius.

## 2. Tyre forces from slip

### 2.1 Slip

With `u` the contact point's forward speed over the ground in the wheel's plane, `v_y` its
sideways speed, `Ω` the wheel's spin and `R` its rolling radius:

```
κ = (Ω R - u) / max(|u|, u_min)            slip ratio
α = atan2(-v_y, max(|u|, u_min))           slip angle (sign by the engine's axis convention)
```

`u_min` is a named constant of about 1 m/s [E]. With a small floor a parked car whose wheel
creeps reports a large slip and pushes with full friction, which shows as a jitter at rest.

### 2.2 The Magic Formula

The steady force as a function of one slip quantity `x` (Bakker, Nyborg & Pacejka 1987;
Pacejka 2012, ch. 4):

```
F(x) = D sin(C atan(B x - E (B x - atan(B x))))
```

`D` is the peak, `C` the shape, `B C D` the slope at zero slip (the slip stiffness), `E` the
curvature near the peak. Four numbers per direction, as the design asks:

```
D   = μ(F_z) F_z
μ   = μ_0 (1 - s_μ (F_z - F_z0) / F_z0)                load sensitivity
K_y = K_y,max sin(2 atan(F_z / F_z,peak))              cornering stiffness against load
K_x = k_x F_z                                          longitudinal slip stiffness
B   = K / (C D)
```

Typical values:

| Quantity | Value | Mark |
|---|---|---|
| `C` | about 1.3 lateral, about 1.65 longitudinal | [P] Pacejka 2012 |
| `E` | at most 1; above it the curve gets a second bend past the peak | [P] Pacejka 2012 |
| `μ_0` on dry asphalt | 0.9 to 1.1 | [E] |
| `s_μ` | 0.05 to 0.15: twice the load gives 5 to 15 % less friction | [D] from the two sets below |
| cornering stiffness | 0.15 to 0.25 of the load per degree at the rated load | [D] from the two sets below |
| `k_x` | 15 to 30 per unit of slip | [E]; 21.5 in the textbook set |

Two published passenger-car sets carry these. Bakker, Nyborg & Pacejka (1987) list a peak
side-force friction of 0.91, 0.87 and 0.83 at 4, 6 and 8 kN with a cornering stiffness of 1038,
1091 and 1017 N/deg [P]. Pacejka (2012, appendix 3) lists a full set for a 205/60R15 tyre at a
reference load of 4000 N: lateral friction 0.99 falling by 0.145 per unit of relative load, a
cornering stiffness of 46 kN/rad at the reference load [D from its coefficients], longitudinal
friction 1.21 falling by 0.037 [P]. In that set the lateral friction and stiffness coefficients
are negative by its sign convention; the friction is their magnitude.

Load sensitivity is a behaviour, not a detail: without it a car's balance does not change with
load transfer. Outside the fitted range of load the inputs are clamped and the force scaled
with the load, never extrapolated.

No complete coefficient set for an off-road tyre was found in a source that can be named here;
for such a tyre the brush model's physical parameters are the more honest start.

### 2.3 The brush model

Three parameters with a meaning: slip stiffness `C_s`, friction `μ`, load `F_z` (Fiala 1954;
Pacejka 2012, ch. 3). With `s = C_s |σ| / (3 μ F_z)` and `σ` the slip (`tan α` in pure side
slip):

```
F = μ F_z (3 s - 3 s^2 + s^3)        s < 1     part of the patch slides
F = μ F_z                            s >= 1    all of it slides
```

The limits are the check: `F -> C_s σ` as `s -> 0`, and `F = μ F_z` at `s = 1`. The force takes
the sign of the slip. It is simpler to test than the Magic Formula and never leaves `μ F_z`;
it has no falling part past the peak.

### 2.4 Combined slip

A tyre that brakes hard steers less. Three public methods, in rising effort:

1. **The friction ellipse.** Compute the two pure-slip forces; if `(F_x / (μ_x F_z))^2 +
   (F_y / (μ_y F_z))^2 > 1`, scale both back onto the ellipse. The design names this one.
2. **The slip vector.** With the theoretical slips `σ_x = κ / (1 + κ)`, `σ_y = tan α / (1 + κ)`,
   `σ = sqrt(σ_x^2 + σ_y^2)`: evaluate one curve at `σ` and split the force along
   `(σ_x, σ_y) / σ` (Pacejka 2012, ch. 3). A locked wheel has `κ = -1`: `1 + κ` is floored at a
   named constant, and at the floor the tyre slides fully against the contact's slip velocity.
   `σ = 0` gives no force and is tested before the division.
3. **Weighting functions** on the pure-slip curves (Pacejka 2012, ch. 4.3), with their
   normalising denominators floored. More coefficients than a pack can be expected to have.

### 2.5 Relaxation length

The force follows the slip over a rolled distance `σ_r`, not at once:

```
dα'/dt = (|u| / σ_r) (α - α')          and the same for κ
```

`σ_r` is of the order of the wheel's radius and grows with load: 0.2 to 0.7 m for a car tyre
sideways, less lengthways [E]. Integrate it exactly:

```
α'_new = α + (α'_old - α) exp(-max(|u|, u_min) h / σ_r)
```

which is stable at any speed and costs one `pexp`. `σ_r` is validated above zero. When the
wheel leaves the ground (`F_z = 0`) the force is zero and the lagged slips are set to zero.

### 2.6 Stability: wheel spin is the stiff state

The wheel `I dΩ/dt = T - R F_x` with `F_x = K_x κ` decays at the rate

```
λ = K_x R^2 / (I u)
```

For `K_x = 80 kN` (4 kN of load), `R = 0.32 m`, `I = 1 kg m^2`: `λ = 8200 / u` per second. An
explicit step at 1/480 s needs `λ h < 2`, so it is unstable below about 8.5 m/s [D]. The cure
is to take the tyre force implicitly in the new spin, one scalar linearisation:

```
c  = max(dF_x/dκ, 0)                          the curve's slope at the current slip, never negative
g  = h R^2 c / (I max(|u|, u_min))
Ω' = Ω + h (T - R F_x) / (I (1 + g))
```

`c` is floored at zero because past the peak the slope is negative and `1 + g` could reach zero:
a division by zero in exactly the wheelspin case. With `c >= 0` the update is stable at any
speed and equals the explicit one where `g` is small.

The chassis sees the same stiffness with its own mass: `λ = Σ K_x / (m u)` lengthways and
`Σ K_y / (m u)` sideways, about `270 / u` and `150 / u` per second for a 1200 kg car [D]. With
`u_min = 1 m/s` that is `λ h = 0.6` at most at 480 Hz: stable, provided the chassis' velocity
is advanced in the substeps. At 60 Hz it is not.

With a relaxation length, spin and lagged slip form an oscillator of frequency
`sqrt(K_x R^2 / (σ_r I))`, about 140 rad/s for the numbers above (`ω h = 0.3`), whose damping
falls with speed (Bernard & Clover 1995). Near standstill it needs damping of its own, a term
on the slip rate, or a parked car shudders. A standstill oracle belongs with step 2: a car on a
slope of 10 % with the brake held moves less than a millimetre in ten seconds.

### 2.7 Surfaces

Multipliers on `μ_0` and a rolling resistance per surface, data of the world. Orders of
magnitude to start from [E], in line with the tables of Gillespie (1992, ch. 4) and Wong
(2008, ch. 3), to be read there before they are pinned:

| Surface | Friction multiplier | Rolling resistance |
|---|---|---|
| asphalt, concrete (dry) | 1.0 | 0.010 to 0.015 |
| the same, wet | 0.6 to 0.8 | 0.010 to 0.015 |
| gravel | 0.6 | 0.02 to 0.03 |
| grass, firm soil | 0.4 to 0.5 | 0.05 to 0.08 |
| mud, sand | 0.3 to 0.4, before sinkage | 0.1 to 0.3 |
| packed snow | 0.2 to 0.3 | 0.03 |
| ice | 0.1 | 0.01 |

## 3. Suspension

### 3.1 The quarter car

Per corner: sprung mass `m_s`, unsprung mass `m_u`, wheel rate `k_w`, tyre rate `k_t`, damper
`c`.

```
k_ride = k_w k_t / (k_w + k_t)                         the two springs in series
f_body ~ sqrt(k_ride / m_s) / (2 pi)
f_hop  ~ sqrt((k_w + k_t) / m_u) / (2 pi)
ζ_body = c / (2 sqrt(k_ride m_s))
ζ_hop  = c / (2 sqrt((k_w + k_t) m_u))
k_w    = k_spring MR^2                                 MR = spring travel per wheel travel
```

The exact pair of frequencies, the closed form for an oracle:

```
ω^2 = (B ± sqrt(B^2 - 4 m_s m_u k_w k_t)) / (2 m_s m_u),     B = m_s (k_w + k_t) + m_u k_w
```

The tyre in series lowers the stiffness a body rides on by about 10 % and its frequency by
about 5 %: 30 and 250 kN/m give 26.8 kN/m, and 300 kg bounces at 1.50 Hz instead of 1.59 [D].
A test that expects `sqrt(k_w / m_s)` is 5 % out. One damper gives two damping ratios; the hop
usually comes out a little less damped than the body.

**Correction (2026-12-04, measured in the built model).** The damping ratios above treat the
damper as standing between the mass and the ground. In the quarter car it stands between the
body and the wheel, and the body's decay is the slowest root of the quartic, not `exp(-ζ ω t)`.
For the engine's default car (300 kg on 36 kN/m, a tyre of 237.8 kN/m under 35 kg, 6000 N·s/m
at each way) the quartic's slowest root is -12.8 per second: the body's swing shrinks by 3.7e-4
a period, and in the landed loop by 4.2e-4. The one-mass estimate with `ζ_body = 0.98` says
0.0021: six times too slow. With 1500 N·s/m (`ζ_body = 0.25` by the one-mass formula, which
says 0.21 a period) the swing shrinks by 0.305 a period at 1.61 Hz. The oracle takes the quartic's root, or a robust fact (the
swing keeps or calms), never the one-mass ratio.

At rest, on level ground, per corner of a symmetric vehicle:

```
spring force = m_s g         spring sag      = m_s g / k_w
tyre force   = (m_s + m_u) g tyre deflection = (m_s + m_u) g / K_z
```

### 3.2 Typical values

All own estimates [E], derived from the ride frequencies that the textbooks give for road
vehicles (1 to 1.5 Hz; Gillespie 1992, ch. 5) and the masses of each class.

| Quantity | Car | Off-road 4×4 | Heavy off-road, 4 to 5 t |
|---|---|---|---|
| sprung mass per corner (kg) | 280 to 350 | 450 to 600 | 650 to 850 |
| unsprung mass per corner (kg) | 30 to 45 | 45 to 90 | 90 to 130 |
| ride frequency (Hz) | 1.0 to 1.5 | 1.1 to 1.6 | 1.2 to 1.7 |
| wheel rate (kN/m) | 12 to 30 | 25 to 55 | 45 to 90 |
| wheel-hop frequency (Hz) | 11 to 15 | 9 to 13 | 8 to 11 |
| damping ratio of the body | 0.25 to 0.40 | 0.30 to 0.45 | 0.30 to 0.50 |
| damper at the wheel (kN s/m) | 1 to 3 | 2 to 5 | 4 to 7 |
| rebound against bump | 2 to 3 times | 2 to 3 times | 1.5 to 2.5 times |
| wheel travel (m) | 0.15 to 0.20 | 0.20 to 0.25 | 0.20 to 0.30 |
| anti-roll rate (kN/m, as defined below) | 5 to 20 | 10 to 30 | 15 to 40 |

A rear ride frequency 10 to 20 % above the front keeps a car from pitching after a bump
(Milliken & Milliken 1995).

### 3.3 The damper

Two rates, `bump_n_s_per_m` while the strut shortens and `rebound_n_s_per_m` while it
lengthens, are what step 1 has. A real damper is softer at high rod speed (a knee at 0.1 to
0.3 m/s and a second, lower slope [E]); a pair of high-speed rates and a knee speed can be
added later as data without changing the scheme. The rate is chosen by the sign of the strut's
rate at the start of the substep and taken implicitly (§0). The damper acts on the strut's rate
as the simulation has it; a filtered or delayed rate would lag the hop mode by tens of degrees
and take damping away.

### 3.4 Stops

- **Bump stop.** Over the last `bump_stop_m` of compression a progressive spring, for instance
  `F = k_stop x (1 + x / bump_stop_m)` with `x` the travel into the stop: no division, a tangent
  that doubles over the stop. Its size follows from the landing it has to take: of the energy
  of a 1 m drop, 2900 J on a 300 kg corner, the spring, the tyre and the bump damping take
  about three quarters over 0.1 m of travel, and a stop of 0.5 to 1 MN/m over 4 cm takes the
  rest [D, E].
- **Droop stop.** At full extension the strut tops out: a stop that pulls. The spring may still
  be preloaded there; the stop carries the preload and the wheel hangs. What must never go
  negative is the tyre's force on the ground.
- Both are stiff, both are springs that hold a load at rest, both are implicit in their
  stiffness (§0, §1.3).

### 3.5 The anti-roll bar

`anti_roll_n_per_m` is the force at each wheel of an axle per metre of difference in the two
wheels' travel, up on one and down on the other:

```
F = k_arb (z_left - z_right)            roll stiffness = k_arb t^2   [N m/rad], t the track
k_arb = G J MR^2 / (L a^2),  J = pi (d^4 - d_i^4) / 32
```

with `G` about 79 GPa for steel, `L` the bar's active length, `a` its lever arm, `d` and `d_i`
its diameters (Milliken & Milliken 1995). A 22 mm solid bar of 1 m with 0.25 m arms at a motion
ratio of 0.7 gives 14.3 kN/m, and 32 kN m/rad on a 1.5 m track [D]. Against a 35 kg wheel that
is `(ω h)^2 = 0.002`: it may be taken from the positions at the start of the substep.

## 4. Soft ground

### 4.1 Pressure and sinkage

A plate of width `b` pressed into soil sinks until (Bekker 1956, 1969; Wong 2008, ch. 2):

```
p = (k_c / b + k_φ) z^n
```

`k_c`, `k_φ` and `n` are constants of the soil; `b` is the smaller side of the contact. Reece's
form, `p = (c k_c' + γ_s b k_φ') (z / b)^n`, has dimensionless moduli and needs the soil's
cohesion and weight; the tables are in Bekker's form.

A rigid wheel of diameter `D` and width `b` under a load `W` (Bekker's approximation, for
moderate sinkage and `n` below about 1.3):

```
z_r = [ 3 W / (b (3 - n) (k_c / b + k_φ) sqrt(D)) ]^(2 / (2 n + 1))
R_c = b (k_c / b + k_φ) z^(n + 1) / (n + 1)                      compaction resistance
```

`R_c` is the work of pressing the rut, per metre travelled: the rolling resistance the design
means by "climbs out of its own rut all the time".

### 4.2 The tyre on soil: two modes

A pneumatic tyre is rigid on soft ground and flattens on firm ground (Wong 2008, ch. 4). The
pressure it can put on the ground is the inflation pressure plus the carcass pressure,
`p_i + p_c` (§1.1). Against the pressure a rigid wheel would need at the bottom of its rut,

```
p_gcr = (k_c / b + k_φ)^(1 / (2 n + 1)) [ 3 W / ((3 - n) b sqrt(D)) ]^(2 n / (2 n + 1))
```

- `p_i + p_c >= p_gcr`: the tyre stays round; `z = z_r`.
- `p_i + p_c < p_gcr`: the tyre flattens and the ground carries `p_i + p_c`:
  `z = ((p_i + p_c) / (k_c / b + k_φ))^(1 / n)`.

**Lower pressure, less sinkage**, and the tyre's own deflection grows instead (§1). This is the
mechanism behind the design's oracle "halving the tyre pressure lowers the sinkage"; a model
that deflects the tyre and then sinks a rigid wheel gives the same rut at every pressure and
cannot pass it.

### 4.3 Traction

Shear stress builds with the shear displacement `j` (Janosi & Hanamoto 1961):

```
τ = (c + p tan φ) (1 - exp(-j / K))
```

`c` cohesion, `φ` the soil's friction angle, `K` the shear deformation modulus, a length. Over
a contact of length `L` and area `A` at a slip `i` (0 to 1) with even pressure, `j` grows from
0 to `i L` along the patch and the thrust is in closed form (Wong 2008, ch. 4):

```
H = (A c + W tan φ) (1 - (K / (i L)) (1 - exp(-i L / K)))
```

As `i -> 0` this tends to `(A c + W tan φ) i L / (2 K)`; below a named small slip that form is
used, so nothing divides by zero. The pull at the hitch is `H - R_c`. On soil this replaces the
slip curve of §2 as the limit of the tyre's force: the smaller of the two applies. No state per
contact is needed.

### 4.4 Soil constants

After Wong (2008, table of terrain values) [P]; `k_c` in kN/m^(n+1), `k_φ` in kN/m^(n+2):

| Terrain | moisture % | n | k_c | k_φ | c (kPa) | φ (deg) |
|---|---|---|---|---|---|---|
| dry sand | 0 | 1.1 | 0.99 | 1528.43 | 1.04 | 28 |
| sandy loam | 15 | 0.7 | 5.27 | 1515.04 | 1.72 | 29 |
| sandy loam | 22 | 0.2 | 2.56 | 43.12 | 1.38 | 38 |
| sandy loam | 11 | 0.9 | 52.53 | 1127.97 | 4.83 | 20 |
| sandy loam | 23 | 0.4 | 11.42 | 808.96 | 9.65 | 35 |
| sandy loam | 26 | 0.3 | 2.79 | 141.11 | 13.79 | 22 |
| sandy loam | 32 | 0.5 | 0.77 | 51.91 | 5.17 | 11 |
| clayey soil | 38 | 0.5 | 13.19 | 692.15 | 4.14 | 13 |
| clayey soil | 55 | 0.7 | 16.03 | 1262.53 | 2.07 | 10 |
| heavy clay | 25 | 0.13 | 12.70 | 1555.95 | 68.95 | 34 |
| heavy clay | 40 | 0.11 | 1.84 | 103.27 | 20.69 | 6 |
| lean clay | 22 | 0.2 | 16.43 | 1724.69 | 68.95 | 20 |
| lean clay | 32 | 0.15 | 1.52 | 119.61 | 13.79 | 11 |
| snow | – | 1.6 | 4.37 | 196.72 | 1.03 | 19.7 |
| snow | – | 1.6 | 2.49 | 245.90 | 0.62 | 23.2 |
| snow | – | 1.44 | 10.55 | 66.08 | 6 | 20.7 |

- **`n` is the character of the ground.** Sand, near 1, pushes back more the deeper the wheel
  goes; wet clay, 0.1 to 0.2, lets the wheel sink to a depth where the pressure hardly rises.
  One exponent for all soils loses the difference between sand and mud.
- The same soil name spans a factor of twenty and more in `k_φ` with moisture. The constants
  are fits to plate tests, not properties of a material; a fit may even have a negative
  modulus. `k_c / b + k_φ` is floored at a named positive value.
- `K` is about 1 cm on firm sandy ground, 2.5 cm on loose sand and 0.6 cm on compacted clay
  [P] Wong 2008, ch. 2.
- "Mud" is no row of the table. A saturated clay row with a lowered friction is the start [E].

### 4.5 Ruts and the second pass

The relations above have no memory. The textbook treatment of repeated loading (Wong 2008,
ch. 2) is that ground loaded before is reloaded along a much steeper line up to the pressure it
has already carried, and follows the first curve again only beyond it. For a deformation layer
of cells:

```
per cell:  z_max   the deepest sinkage it has carried
           p_max   the ground pressure that made it

a wheel with ground pressure p over the cell:
    p <= p_max:   no further sinkage; the wheel rides in the rut at depth z_max
    p >  p_max:   z = (p / (k_c / b + k_φ))^(1 / n);  z_max = z;  p_max = p
```

- The second wheel in a rut sinks no further and pays no compaction resistance: `R_c` counts
  only new depth. That is the design's oracle "sinks less the second time".
- **A pass is counted when a wheel enters a cell**, not per substep: a parked wheel at 480 Hz
  must not pack the ground 480 times a second. With the rule above nothing depends on the count
  at all; a counter, if a pack wants one, goes up on entry.
- More slip digs deeper. A linear term `z = z_0 + k_slip i`, with `k_slip` of a few centimetres
  per unit of slip [E], is the simplest form and is data per surface.
- The layer is **state of the running world** (rule 6): hashed, saved by `sim.save`, and written
  to the document only when the session keeps the result. Its cells are visited in a fixed
  order, their number is capped, and the recovery the design asks for is a slow, exact decay of
  `z_max` per tick.

### 4.6 Stability and pitfalls

- With the sinkage in closed form the soil is not a spring that is integrated: the load comes
  from the tyre's spring, the sinkage follows from the load of the last substep, and the wheel
  stands that much lower. No limit on the step arises. A model that gives every cell an elastic
  stiffness (Krenn & Hirzinger 2009) is richer and brings a stiff contact with it, with
  stiffness per area of 1e7 to 1e9 Pa/m, far past the bound of §0 for a wheel; it is not
  proposed.
- The sinkage of a substep is limited to a named rate so that a wheel dropped on mud does not
  step down by its whole rut at once.
- Guards: `z` floored before `z^n` when `n < 1` is differentiated; `n`, `K` and `b` validated
  above zero, `n` below 3; the argument of every `ppowf` non-negative; a result that is not
  finite is an error of the step, not a value of the world.

## 5. The drivetrain

### 5.1 Engine

A torque curve as points of speed and torque, linear between, less a friction torque that rises
with speed (a constant, a linear and a quadratic term; Heywood 1988, ch. 13):

```
T = throttle × T_curve(Ω_e) - (f_0 + f_1 Ω_e + f_2 Ω_e^2)
```

The power is the curve's product with the speed; a stated peak power is not a second input.
Orders of magnitude [E]: a 2 litre petrol engine gives about 200 N m and 110 kW with its peak
torque at half to three quarters of its limit speed; a large diesel without a turbocharger
about 400 N m at 1800 rpm and 120 kW; engine and flywheel have 0.15 to 0.3 kg m² in a car and
about 1 kg m² in a heavy diesel.

### 5.2 Clutch and shifting

The engine and the driven wheels are separate states with separate inertias; the clutch joins
them with a torque up to its capacity:

```
slipping:   T = sign(ΔΩ) min(T_cap, |ΔΩ| / (h (1 / I_a + 1 / I_b)))
locked:     one inertia; unlock when the torque needed exceeds T_cap
```

The second term in the `min` is the most torque that removes the speed difference in one
substep; without it the difference overshoots and changes sign every step. This limit is right
here because friction opposes relative motion (compare §1.3). Locking and unlocking is a state
with hysteresis (lock below a named speed difference, unlock above the capacity), never a stiff
spring. The capacity is 1.2 to 2 times the peak engine torque [E] and closes over a few tenths
of a second.

**A shift needs no special rule.** The clutch opens, the ratio changes while no torque passes,
the clutch closes; the engine's speed is pulled to the new ratio's by the clutch torque, whose
reaction acts on the wheels. Angular momentum is not conserved across a ratio, because the
gearbox reacts on its casing, so no speed is rescaled by a ratio of inertias. The design's
oracle, a shift drops the engine speed by the ratio of the gears, follows once the clutch has
locked.

Through a locked clutch the wheels feel the engine's inertia times the square of the total
ratio: 0.25 kg m² at 14:1 is 49 kg m², many times a wheel's [D]. The implicit spin update of
§2.6 uses the inertia that is actually connected.

A torque converter, if wanted: pump torque `C(s) Ω_p^2`, turbine torque `r(s)` times that, `s`
the speed ratio; a stall ratio near 2 and coupling near `s = 0.9` [E].

### 5.3 Differentials

With `T_in` the torque into the cage and `ΔT` the torque the differential can pass from the
faster to the slower output:

| Type | Rule |
|---|---|
| open | both outputs get `T_in / 2`; the cage turns at the mean of the two |
| locked | both outputs turn alike; the tyres decide the torques |
| limited slip | `T_slow = T_in / 2 + ΔT`, `T_fast = T_in / 2 - ΔT`, locked while less than `ΔT` is needed |
| speed-sensitive | `ΔT = c_v |ΔΩ|` |

For a torque-sensing unit with a bias ratio `TBR = T_slow / T_fast`:

```
ΔT = T_in (TBR - 1) / (2 (TBR + 1))
```

Bias ratios of 1.5 to 3 for clutch types and 2.5 to 4 for gear types, a preload of 50 to
100 N m [E]. How a preload and the torque-sensing part combine (the larger of the two, or the
sum) differs between designs; it is a field of the data, not a constant of the engine. `ΔT` is
limited in a substep like the clutch's torque. A centre differential or a locked transfer case
is the same element between the two axles; a low range of 2 to 4 to 1 [E] is one more ratio.

### 5.4 Order and pitfalls

- Inside a substep: tyre forces, then clutch and differentials, then wheel and engine speeds,
  then the chassis. The order is fixed; wheels and axles are visited by index.
- The thresholds (lock speed, the slip below which a limit form is used) are named constants.
- Oracles as the design lists them; top speed where `(0.5 ρ C_d A v^2 + C_rr m g) v` meets the
  power at the wheels.

## For step 1

Step 1 is the suspension and the tyre as a spring of air. What a worker's spec needs beyond the
design:

### The integration scheme

The chassis stays the library's body; the wheels and a **private copy of the chassis' rigid-body
state** (pose, linear and angular velocity, read from the body at the start of the tick) are
integrated together in the substeps. Holding the chassis still over the substeps is not an
option (§0, §2.6).

Per substep `h = 1 / (60 × wheel_substeps)`, vehicles in id order, wheels in index order:

1. **Kinematics.** From the chassis copy: each strut's mount point, its axis and the mount's
   velocity (`v + ω × r`). Each wheel has two states, its strut length and its rate along the
   axis.
2. **Forces from positions.** The spring and the two stops from the strut length; the tyre and
   the rim from the tyre's deflection against the ground (below); the anti-roll bar from the
   two strut lengths of the axle. Each returns a force and, for the stops and the rim, its
   tangent stiffness.
3. **Wheel velocity, linearly implicit:**

   ```
   w' = (w + h (ΣF + Σ c_j v_j) / m_u) / (1 + h Σ c_j / m_u + h^2 Σ k_imp / m_u)
   ```

   `ΣF` the forces of 2 along the axis with gravity, `c_j` the dampers on the wheel (the strut's
   bump or rebound rate against the mount's velocity `v_j`, the tyre's against the ground),
   `k_imp` the tangent stiffness of the stops and the rim that are engaged. The suspension
   spring and the tyre spring are not in `k_imp`: they stay symplectic, so their decay is the
   data's and not the scheme's.
4. **Chassis copy.** Each strut pushes the chassis at its mount with the spring and stop force
   of 2 and the damper force at the new wheel velocity `w'`; the perpendicular parts of the
   tyre's force act as said below. Velocities from the summed force and torque with gravity,
   then the pose from the new velocities (symplectic). Every stiffness against the chassis'
   mass is inside the bound of §0.
5. **Wheel position** from `w'`.

After the last substep the sum of what the wheels did to the chassis goes to the library as a
**force and a torque at the centre of mass, held over the tick's step** (the mean over the
substeps), not as one impulse at its start; the copy is thrown away and read anew next tick.
Contacts of the chassis with the world remain the library's; the copy does not know them within
a tick.

At the command surface a wheel is refused, by field name and with the nearest valid value, when
`h^2 (k_w + K_z) / m_u` exceeds a named bound (1 is a safe choice against the limit of 4), and
likewise each corner against its share of the chassis. That check replaces today's caps of 2000
and 100.

### Which velocity the damper sees

The damper sees the copy's velocities inside the substeps. The copy starts from the body's
velocity at the start of the tick, which with a held force carries no leftover of gravity: a
vehicle at rest has the wheels' force equal to its weight in every one of the library's
substeps, and its velocity is zero at the end of each. With an impulse at the start of the step
it would not be: the body would end every tick falling at `(S - 1) / (2 S)` of a tick's gravity
(S the library's substeps), which is the gravity kick `physics.md` describes for today's
controller, and the damper would see that as motion. The held force is expected to remove the
need for that correction; the rest oracle below decides it.

### Contact geometry, and its cost

The choice: **one shape cast of the wheel's cylinder per wheel per tick**, along the strut's
axis from the chassis' pose at the start of the tick. It returns a point, a normal and what was
hit. Within the tick's substeps the ground under that wheel is the plane through that point
with that normal; the tyre's deflection is the wheel's radius less the wheel centre's distance
to the plane, zero when negative.

- Cost: one cast per wheel per tick, 4 for a car, against 32 if every substep cast anew. The
  count is reported in `sim.state` and asserted in a test (rule 18).
- What it loses: an edge met in the middle of a tick is seen up to one tick late, half a metre
  at 30 m/s, and then as a jump in deflection. The cylinder softens this, since it touches a
  kerb ahead of the axle with a tilted normal, and the tyre spring and rim stop take the rest.
  If the single-bump oracle shows a dependence on where in the tick the bump falls, the next
  step is a second cast at the pose predicted for the end of the tick and a plane interpolated
  between the two: 8 casts for a car.
- The cast leaves the chassis' own collider out, as today's rays do. A hit on a dynamic body
  pushes that body back at the contact point with the opposite force.

### Where the forces act

- The tyre's normal force acts on the wheel at the contact point along the contact normal.
- Its part along the strut's axis reaches the chassis through the spring, the damper and the
  stops, at the strut's mount, along the axis.
- Its part across the axis, and from step 2 the grip forces, go through the suspension's links,
  which are not modelled: they act on the chassis at the contact point. That gives the full
  pitch and roll moments of a suspension without anti-dive or a raised roll centre; a height
  at which these forces act can become data later.
- Step 1 has no slip curve yet. Until step 2 the drive, brake and side forces of today's
  controller have to be carried by the new module in their present form (an open point for the
  design), or the old oracles cannot be passed.

### Today's fields

- Today's `stiffness` is in newtons per metre per kilogram of the body, per wheel:
  `spring_n_per_m = stiffness × body mass`. Today's `damping` maps the same way onto both
  `bump_n_s_per_m` and `rebound_n_s_per_m`. The default of 30 on a 1200 kg body is 36 kN/m per
  wheel.
- A file that sets none of the tyre fields has no tyre spring and no wheel mass: the wheel
  follows the ground and the strut is the only spring. Then today's closed forms (the sag of
  `g / (wheels × stiffness)`) hold unchanged, and the file's text is kept. Decided and built so
  (2026-12-04); the alternative, a default tyre under every old vehicle, adds about a
  centimetre of sag and moves those oracles. The anti-roll bar is a list on the vehicle, not a
  number on a wheel: `anti_roll: [{wheels: [i, j], n_per_m}]`.

### Never crash

Ranges at the command surface, each refused by field name with the nearest valid value: masses,
rates, lengths and the pressure finite; `wheel_mass_kg` above a named minimum when a tyre is
set; `tyre_width_m`, `tyre_sidewall_m` and the radius above zero and the sidewall below the
radius; `travel_m` and `bump_stop_m` above zero and the stop within the travel;
`wheel_substeps` 1 to 32; the stability bound above. In the step: no division without a floor,
no `ppowf` of a negative number, and a vehicle whose step produces a number that is not finite
is put back to its last finite state and reported, never written into the world. `panic_hunt`
covers `vehicle.set` on every new field while playing, the pressure at zero among them.

### Oracles, with tolerances

On a symmetric vehicle on level ground unless said:

| Oracle | Closed form | Tolerance |
|---|---|---|
| static sag of the spring | `m_s g / k_w` | 1 mm |
| static deflection of the tyre | `(m_s + m_u) g / K_z` | 1 mm |
| body bounce and wheel hop, dampers off | the two roots of §3.1 | 2 % |
| decay of the body's bounce | `ζ_body` of §3.1, from the logarithmic decrement | 10 % of `ζ` |
| energy, dampers off, small bounce | no drift: the mean over each period stays within 2 % of the first over 1000 periods | – |
| tyre deflection at half the pressure | the ratio `K_z(p) / K_z(p / 2)` of §1.1: 1.74 for a 205/60R15 from 220 kPa, not 2 | 2 % |
| drop from 1 m | peak tyre load `<= sqrt(2 K_z E)` while below the rim, `E = (m_s + m_u) g (1 m + all travel)` | none above |
| the same drop | every number finite; at rest within 2 s; rim strikes 0 | – |
| the same drop at a quarter pressure | rim strikes at least 1, if the default vehicle's numbers give one: to be computed before it is pinned | – |
| single bump at speed | peak body acceleration lower at half pressure | strictly |
| rest | after 30 s no position has moved by more than 1e-9 m over the next 600 ticks | – |
| old file | today's sag, speed and braking oracles of `physics.md` | as today |
| determinism | two runs and native against wasm: the same hash | bit for bit |
| work | shape casts per tick = wheels; substeps per tick = `wheel_substeps` | exact |

Symplectic Euler does not conserve energy exactly: it oscillates within a period by a relative
`ω h / 2` (1 % for the body's bounce) without drifting, which is why the energy oracle is a
mean over a period.

**As built (2026-12-04).** Three rows came out other than first asked, and the table says so:

- *Decay of the body's bounce*: the quartic's root (§3.1, the correction), 3.7e-4 a period for
  the default car; the one-mass `ζ_body` is six times off.
- *Rest*: stronger than the 1e-9 m asked. What the wheels give never cancels gravity to the
  last bit, so a stepped body creeps at under a nanometre a second however long it waits. The
  physics holds a vehicle still that stands on all its wheels under a micrometre a second: the
  physics' state hash of a settled car is equal 600 ticks on, to the bit.
- *Single bump at speed*: 12.6 m/s^2 upward on tyres at 220 kPa and 16.7 at 440 for a strip
  5 cm high at 8 m/s; the rebound is the damper's (6.1 against 6.4).
- The rest as asked: the sag 81.75 mm (closed form 81.75), the tyre 13.8 mm (13.8), the bounce
  1.62 Hz and the hop 14.1 Hz, the squash 1.78 times at half the pressure (1.75), 2.8 times at
  a quarter, the metre's drop onto the rim at a quarter of the pressure and not at the default,
  at rest within two seconds; the casts per tick are the wheels, reported as `casts`.
- Known: today's side forces, sized at the contact and applied towards the centre of mass with
  a roll influence of 0.1, feed the body's roll when a vehicle has no damping (1.6 to 20 degrees
  in 120 periods). Step 2 applies them at one point.

## Uncertain

- **The tread-width term of §1.1** (`1.03 - 0.004 AR`) and the fit's range are as recalled from
  Gent & Walter (2006); Rhyne's paper itself was not read. Read the source before pinning the
  default; without the term the stiffness comes out about 10 % higher.
- **Whether Rhyne's stiffness is a secant or a tangent** at the rated load: unsure.
- **The two tyre sets of §2.2** are quoted from the 1987 paper and the 2012 book; table and
  appendix numbers are to be confirmed there.
- **Load dependence of the relaxation length** is in Pacejka (2012); its formula is left out
  because the sign of one exponent could not be confirmed.
- **Heavy-truck and large off-road tyres**: no stiffness or slip data from a source that can be
  named here.
- **Rim strike**: no public bottoming data; the fraction and the stop are estimates.
- **Soil**: the table is Wong's as transcribed; one value (heavy clay at 25 %, cohesion) should
  be checked. Snow and mud beyond the table: nothing verified.
- **The held force and the library's substeps** (*Which velocity the damper sees*) is reasoned
  from `physics.md`, not measured.
- **Suspension, damper, driveline and surface values** are own estimates throughout.

## Sources

- E. Bakker, L. Nyborg, H. B. Pacejka, "Tyre Modelling for Use in Vehicle Dynamics Studies",
  SAE Technical Paper 870421, 1987.
- E. Bakker, H. B. Pacejka, L. Lidner, "A New Tire Model with an Application in Vehicle Dynamics
  Studies", SAE Technical Paper 890087, 1989.
- M. G. Bekker, *Theory of Land Locomotion*, University of Michigan Press, 1956; *Introduction
  to Terrain-Vehicle Systems*, University of Michigan Press, 1969.
- J. E. Bernard, C. L. Clover, "Tire Modeling for Low-Speed and High-Speed Calculations", SAE
  Technical Paper 950311, 1995.
- J. C. Dixon, *Tires, Suspension and Handling*, 2nd ed., SAE, 1996.
- E. Fiala, "Seitenkräfte am rollenden Luftreifen", *VDI-Zeitschrift* 96, 1954.
- A. N. Gent, J. D. Walter (eds.), *The Pneumatic Tire*, NHTSA, DOT HS 810 561, 2006.
- T. D. Gillespie, *Fundamentals of Vehicle Dynamics*, SAE, 1992.
- E. Hairer, C. Lubich, G. Wanner, *Geometric Numerical Integration*, 2nd ed., Springer, 2006
  (symplectic Euler and its energy behaviour).
- J. B. Heywood, *Internal Combustion Engine Fundamentals*, McGraw-Hill, 1988.
- Z. Janosi, B. Hanamoto, "The analytical determination of drawbar pull as a function of slip
  for tracked vehicles in deformable soils", Proc. 1st Int. Conf. on Terrain-Vehicle Systems,
  Turin, 1961.
- R. Krenn, G. Hirzinger, "SCM: a soil contact model for multi-body system simulations", 11th
  European Regional Conference of the ISTVS, Bremen, 2009.
- W. F. Milliken, D. L. Milliken, *Race Car Vehicle Dynamics*, SAE, 1995.
- H. B. Pacejka, *Tyre and Vehicle Dynamics*, 3rd ed., Butterworth-Heinemann, 2012.
- A. R. Reece, "Principles of soil-vehicle mechanics", *Proc. Institution of Mechanical
  Engineers, Automobile Division* 180, 1965.
- T. B. Rhyne, "Development of a Vertical Stiffness Relationship for Belted Radial Tires", *Tire
  Science and Technology* 33(3), 2005, doi:10.2346/1.2174340.
- J. Y. Wong, *Theory of Ground Vehicles*, 4th ed., Wiley, 2008.

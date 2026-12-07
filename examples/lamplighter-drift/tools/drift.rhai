// The glider's flight (examples/lamplighter-drift/README.md). Runs every tick while the game
// plays: reads the pitch the pilot holds and moves the glider through the world's wind and
// the updrafts over the chimneys. `ground.rhai` and `lamps.rhai` run after it, each with
// its own data: a script shares nothing with another but the world's variables.
const CHIMNEY_X = @CHIMNEY_X@;
const CHIMNEY_Y = @CHIMNEY_Y@;
if variable("phase") == 1 {
  let dt = 1.0 / 60.0;
  let x = variable("x");
  let y = variable("y");
  let s = variable("s");
  // The wing: the pitch sets the path; a slow wing stalls and drops its nose.
  let theta = @THETA0@ + action("Pilot", "pitch") * @THETA_R@;
  if s < @S_STALL@ && theta > @THETA0@ { theta = @THETA0@ - 0.35; }
  // The speed along the path: a dive gains, a climb loses, and drag settles it.
  s = s + (0.0 - @G@ * sin(theta) - (s - @S_CRUISE@) * @K@) * dt;
  if s < @S_MIN@ { s = @S_MIN@; }
  if s > @S_MAX@ { s = @S_MAX@; }
  // The air: the world's wind, and the updraft over a chimney that smokes.
  let air = wind();
  let up = 0.0;
  for i in 0..@NCHIM@ {
    if abs(x - CHIMNEY_X[i]) < 2.2 && y > CHIMNEY_Y[i] && y < CHIMNEY_Y[i] + 16.0 { up = @LIFT@; }
  }
  x = x + (s * cos(theta) + air[0]) * dt;
  y = y + (s * sin(theta) + up) * dt;
  if y > @Y_CEIL@ { y = @Y_CEIL@; }
  if x < @X_LO@ { x = @X_LO@; }
  if x > @X_HI@ { x = @X_HI@; }
  emit("var.set", #{name: "x", value: x});
  emit("var.set", #{name: "y", value: y});
  emit("var.set", #{name: "s", value: s});
  // The glider, and the focus the camera follows (a little behind the glider's rise and dip).
  let fy = variable("fy") + (y - variable("fy")) * 0.06;
  emit("var.set", #{name: "fy", value: fy});
  emit("entity.set", #{id: "Focus", position: [x, fy + 2.0, 0.0]});
  emit("entity.set", #{id: "Glider", position: [x, y, 0.0], roll_deg: @ROLL_SIGN@ * theta * 57.29577951308232});
}

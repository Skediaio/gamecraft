// Six times a second: the readings of the machine the player works, from the world (its
// tool's load, its body's tip, its blade's height over the ground), and the hint for the HUD.
let h = 0;
let k = variable("kind");
let held = 0.0;
let tip = 0;
let blade = 0;
if variable("phase") == 1 {
  let m = variable("machine");
  if m == "" {
    h = 5;
  } else if k == 1 {
    held = load("Excavator bucket");
    h = 1;
  } else if k == 2 {
    held = load(m + " body");
    tip = round(tilt(m + " body") - tilt(m));
    h = 2;
  } else if k == 3 {
    let b = position("Dozer blade");
    blade = round(100.0 * (b[1] - ground(b[0], b[2])));
    h = 3;
  }
}
held = round(10.0 * held) / 10.0;
if held != variable("load_m3") { emit("var.set", #{name: "load_m3", value: held}); }
let fill = round(100.0 * held / @CAP_EXCAVATOR@);
if k == 1 && fill != variable("fill_pct") { emit("var.set", #{name: "fill_pct", value: fill}); }
if tip != variable("tip_deg") { emit("var.set", #{name: "tip_deg", value: tip}); }
if blade != variable("blade_cm") { emit("var.set", #{name: "blade_cm", value: blade}); }
// The machine that lies over, by name: the one the player sits in, or the nearest it stands by.
let over = "";
if variable("phase") == 1 {
  let p = position("Player");
  let near = @CRANE_REACH@;
  for name in ["Excavator", "Dumper", "Dumper HD", "Dozer"] {
    let q = position(name);
    let away = sqrt((q[0] - p[0]) * (q[0] - p[0]) + (q[2] - p[2]) * (q[2] - p[2]));
    if away < near && tilt(name) > @OVER_DEG@ { over = name; near = away; }
  }
  if variable("crane") == 1 { h = 7; } else if over != "" { h = 6; }
}
if over != variable("over") { emit("var.set", #{name: "over", value: over}); }
if h != variable("hint") { emit("var.set", #{name: "hint", value: h}); }

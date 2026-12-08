// The clock of the race, ten times a second: the time in seconds and as words for the HUD.
if variable("phase") == 1 {
  let t = (event.tick - whole(variable("t0"))) / 60.0 + variable("penalty_s");
  let m = floor(t / 60.0);
  let r = t - m * 60.0;
  let w = floor(r);
  let d = round((r - w) * 10.0);
  if d >= 10.0 { d = 0.0; w = w + 1.0; }
  let a = text(w);
  if w < 10.0 { a = "0" + a; }
  emit("var.set", #{name: "time_s", value: t});
  emit("var.set", #{name: "clock_text", value: text(m) + ":" + a + "." + text(d)});
}
// The player's best time over this course, in this weather, as words for the screens.
let best = "best_dry_s";
if variable("wet") == 1 { best = "best_wet_s"; }
// `has_best` says whether there is one, for the HUD (a widget bound to an empty text would
// show its label with nothing after it).
if has_record(best) == 1 {
  let b = record(best);
  let bm = floor(b / 60.0);
  let br = b - bm * 60.0;
  let bw = floor(br);
  let bd = round((br - bw) * 10.0);
  if bd >= 10.0 { bd = 0.0; bw = bw + 1.0; }
  let ba = text(bw);
  if bw < 10.0 { ba = "0" + ba; }
  emit("var.set", #{name: "best_text", value: text(bm) + ":" + ba + "." + text(bd)});
  if variable("has_best") == 0 {
    emit("var.set", #{name: "has_best", value: 1});
  }
}

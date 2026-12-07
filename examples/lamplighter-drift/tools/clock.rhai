// The clock until night, for the HUD: the text when the second changes, the share of the
// evening left six times a second.
if variable("phase") == 1 {
  let left = @NIGHT_TICKS@ - (event.tick - whole(variable("t0")));
  if left < 0 { left = 0; }
  if left % 60 == 0 {
    let s = left / 60;
    let r = s - s / 60 * 60;
    let ss = text(r);
    if r < 10 { ss = "0" + ss; }
    emit("var.set", #{name: "clock_text", value: text(s / 60) + ":" + ss});
  }
  emit("var.set", #{name: "night_share", value: left * 1.0 / @NIGHT_TICKS@});
}

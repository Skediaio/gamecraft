// The evening wind (README.md, *The wind*): it turns every half minute, with a lull of a few
// seconds before it springs up from the other side. Twice a second the world's wind is set,
// so the smoke, the sound and the glider all take the same air.
if variable("phase") == 1 {
  let m = ((event.tick - whole(variable("t0"))) * 1.0 / 60.0) % 48.0;
  let from_west = m < 12.0 || m >= 36.0;
  let u = @WIND_MAX@ * min(1.0, abs((m + 12.0) % 24.0 - 12.0) / 6.0);
  let dir = 90.0;
  if from_west { dir = 270.0; }
  emit("environment.set", #{wind_speed_mps: u, wind_direction_deg: dir});
  emit("var.set", #{name: "wind_speed", value: u});
  if u < 0.6 {
    emit("var.set", #{name: "wind", value: "calm"});
  } else if from_west {
    emit("var.set", #{name: "wind", value: "east"});
  } else {
    emit("var.set", #{name: "wind", value: "west"});
  }
}

// The weather is the player's choice on the start menu: a race in the rain begins when `wet`
// is set, and the rain makes the ground grip less (the engine's `rain`), so the times differ.
if variable("wet") == 1 {
  emit("environment.set", #{rain: 1.0, cloud_cover: 0.9, wind_speed_mps: 6.0, mist: 0.15});
} else {
  emit("environment.set", #{rain: 0.0, cloud_cover: 0.25, wind_speed_mps: 3.0, mist: 0.0});
}
if variable("phase") == 0 {
  emit("var.set", #{name: "phase", value: 1});
}

// What happens when the game turns: the race begins (the driver gets in, the clock starts),
// the course is done (the time is kept as the player's best) or the race is lost.
if variable("phase") == 1 {
  emit("vehicle.enter", #{entity: "Driver", vehicle: "Car"});
  emit("var.set", #{name: "t0", value: event.tick});
  emit("var.set", #{name: "next", value: 1});
  emit("var.set", #{name: "gate", value: 0});
  emit("var.set", #{name: "penalty_s", value: 0});
  emit("var.set", #{name: "rolled_since", value: 0});
  emit("var.set", #{name: "time_s", value: 0});
  emit("timer.start", #{id: "limit"});
  emit("message.show", #{text: #{key: "rr.msg_go"}, seconds: 3, role: "objective"});
}
if variable("phase") == 3 {
  emit("objective.set", #{id: "course", status: "done"});
  emit("timer.stop", #{id: "limit"});
  if variable("wet") == 1 {
    emit("record.set", #{name: "best_wet_s", value: variable("time_s"), keep: "min"});
  } else {
    emit("record.set", #{name: "best_dry_s", value: variable("time_s"), keep: "min"});
  }
  emit("message.show", #{text: #{key: "rr.msg_won"}, seconds: 4, role: "objective"});
}
if variable("phase") == 4 {
  emit("objective.set", #{id: "course", status: "failed"});
  emit("timer.stop", #{id: "limit"});
}

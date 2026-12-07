// What happens when the game turns: the start (the clock of the night starts), the end by
// a crash or by the night (the objective fails), and the win (a point per second left).
if variable("phase") == 1 {
  emit("var.set", #{name: "t0", value: event.tick});
  emit("timer.start", #{id: "night"});
  emit("message.show", #{text: #{key: "ld.msg_go"}, seconds: 3, role: "objective"});
  emit("music.play", #{track: "air", fade_s: 1.0});
}
if variable("phase") == 2 {
  emit("objective.set", #{id: "light", status: "failed"});
  emit("timer.stop", #{id: "night"});
  emit("music.stop", #{fade_s: 1.0});
  emit("sound.emit", #{entity: "Glider", level_db: 92.0, event: "lamplighter.lost"});
  emit("var.set", #{name: "score", value: variable("lit") * @LAMP_POINTS@});
}
if variable("phase") == 3 {
  let left = @NIGHT_TICKS@ - (event.tick - whole(variable("t0")));
  if left < 0 { left = 0; }
  emit("objective.set", #{id: "light", status: "done"});
  emit("timer.stop", #{id: "night"});
  emit("music.stop", #{fade_s: 2.0});
  emit("sound.emit", #{entity: "Glider", level_db: 92.0, event: "lamplighter.won"});
  emit("var.set", #{name: "score", value: @LAMPS@ * @LAMP_POINTS@ + left / 60});
}

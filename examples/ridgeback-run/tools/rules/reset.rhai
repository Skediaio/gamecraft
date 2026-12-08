// The reset key during a race: the car goes back to the road just before the last gate it
// took, at rest, facing the way the course runs and level with the road there, on its wheels
// again however it lay, for a penalty of time. The heading and the slope of each spot are the
// world's: tools/slopes.py measured the road under the car's wheels when the world was built.
if variable("phase") == 1 {
  let g = whole(variable("gate"));
  let spot = "Reset " + text(g);
  let p = position(spot);
  emit("body.teleport", #{entity: "Car", position: [p[0], p[1] + @RESET_CLEARANCE@, p[2]],
                          yaw_deg: variable("yaw" + text(g)),
                          pitch_deg: variable("pitch" + text(g)),
                          roll_deg: variable("roll" + text(g)), still: true});
  emit("var.set", #{name: "penalty_s", add: @PENALTY_S@});
  emit("var.set", #{name: "rolled_since", value: 0});
  emit("message.show", #{text: #{key: "rr.msg_reset", args: #{penalty: @PENALTY_S@}}, seconds: 3, role: "warning"});
}

// The gates of the course, ten times a second: the car takes them in their order or misses
// one (a penalty), it reaches the finish, or it stays on its roof too long and the race is
// lost.
if variable("phase") == 1 {
  let n = whole(variable("next"));
  if n <= @GATE_COUNT@ {
    if distance("Car", "Gate " + text(n)) < @GATE_RADIUS@ {
      emit("var.set", #{name: "gate", value: n});
      emit("var.set", #{name: "next", value: n + 1});
      emit("message.show", #{text: #{key: "rr.msg_gate", args: #{n: n, count: @GATE_COUNT@}}, seconds: 2, role: "objective"});
    } else if n < @GATE_COUNT@ {
      if distance("Car", "Gate " + text(n + 1)) < @GATE_RADIUS@ {
        emit("var.set", #{name: "penalty_s", add: @PENALTY_S@});
        emit("var.set", #{name: "gate", value: n});
        emit("var.set", #{name: "next", value: n + 2});
        emit("message.show", #{text: #{key: "rr.msg_missed", args: #{n: n, penalty: @PENALTY_S@}}, seconds: 3, role: "warning"});
      }
    }
  } else {
    if distance("Car", "Finish") < @GATE_RADIUS@ {
      emit("var.set", #{name: "time_text", value: variable("clock_text")});
      emit("var.set", #{name: "phase", value: 3});
    }
  }

  if tilt("Car") > @ROLLED_DEG@ {
    if variable("rolled_since") == 0 {
      emit("var.set", #{name: "rolled_since", value: event.tick});
      emit("message.show", #{text: #{key: "rr.msg_rolled"}, seconds: 4, role: "warning"});
    } else if event.tick - whole(variable("rolled_since")) > @ROLLED_TICKS@ {
      emit("var.set", #{name: "lost_reason", value: 1});
      emit("var.set", #{name: "phase", value: 4});
    }
  } else {
    if variable("rolled_since") != 0 {
      emit("var.set", #{name: "rolled_since", value: 0});
    }
  }
}

// The bucket key (F). A load on board asks dump.rhai for the dump (a tick later); nothing
// on board: a scoop at the stockpile, levelling on the pad (README: the seams).
let m = variable("machine");
if variable("phase") == 1 && m != "" {
  if variable("load_m3") > 0.0 {
    emit("var.set", #{name: "dump_ask", value: 1});
  } else {
    let cap = variable("capacity");
    let p = position(m);
    let key = "loader";
    if m == "Dumper" { key = "dumper"; }
    if m == "Dumper HD" { key = "hd"; }
    let stock = pow(pow(p[0] - @STOCKPILE_X@, 2.0) + pow(p[2] - @STOCKPILE_Z@, 2.0), 0.5);
    let pad = pow(pow(p[0] - @PAD_X@, 2.0) + pow(p[2] - @PAD_Z@, 2.0), 0.5);
    if stock <= @STOCKPILE_R@ && cap > 0.0 {
      // The ground sinks where the bucket dug: ahead and to the left, where the stockpile
      // stands (a machine at the scoop point has it on its left), never under its wheels.
      let f = facing(m);
      let x = p[0] + @DIG_AHEAD@ * f[0] + @DIG_SIDE@ * f[2];
      let z = p[2] + @DIG_AHEAD@ * f[2] - @DIG_SIDE@ * f[0];
      emit("terrain.sculpt", #{op: "lower", center: [x, z], radius_m: @SCOOP_R@, strength_m: cap / 18.0, falloff: 0.5});
      emit("var.set", #{name: "load_m3", value: cap});
      emit("var.set", #{name: "load_" + key, value: cap});
      emit("entity.set", #{id: m + " load", visible: true});
      emit("sound.emit", #{entity: m, level_db: 94.0, event: "spoilbank.scoop"});
      emit("message.show", #{text: #{key: "sb.msg_scooped", args: #{m3: cap}}, seconds: 3, role: "objective"});
    } else if pad <= @PAD_R@ {
      emit("terrain.sculpt", #{op: "flatten", center: [p[0], p[2]], radius_m: @BLADE_R@, height_m: @PAD_H@, strength: @BLADE_S@, falloff: 0.5});
      emit("sound.emit", #{entity: m, level_db: 90.0, event: "spoilbank.level"});
      emit("message.show", #{text: #{key: "sb.msg_levelled"}, seconds: 2, role: "objective"});
    } else {
      let mk = "sb.msg_nothing";
      if cap <= 0.0 { mk = "sb.msg_no_tool"; }
      emit("message.show", #{text: #{key: mk}, seconds: 3, role: "warning"});
    }
  }
}

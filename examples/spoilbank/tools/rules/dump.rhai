// Asked by bucket.rhai (a load on board, the bucket key pressed): the load is set down
// where the machine stands. A dump raises the ground round the machine by the volume set
// down; the load is a number of m3 (the README's seam: soil, step 1).
let m = variable("machine");
if variable("dump_ask") == 1 && variable("phase") == 1 && m != "" && variable("load_m3") > 0.0 {
  let load = variable("load_m3");
  let p = position(m);
  let key = "loader";
  if m == "Dumper" { key = "dumper"; }
  if m == "Dumper HD" { key = "hd"; }
  emit("terrain.sculpt", #{op: "raise", center: [p[0], p[2]], radius_m: @DUMP_R@, strength_m: load / 50.0, falloff: 0.5});
  emit("var.set", #{name: "dump_ask", value: 0});
  emit("var.set", #{name: "load_m3", value: 0.0});
  emit("var.set", #{name: "load_" + key, value: 0.0});
  emit("entity.set", #{id: m + " load", visible: false});
  emit("sound.emit", #{entity: m, level_db: 96.0, event: "spoilbank.dump"});
  let mk = "sb.msg_dumped";
  let job = variable("job");
  let crush = pow(pow(p[0] - @CRUSHER_X@, 2.0) + pow(p[2] - @CRUSHER_Z@, 2.0), 0.5);
  let hollow = pow(pow(p[0] - @HOLLOW_X@, 2.0) + pow(p[2] - @HOLLOW_Z@, 2.0), 0.5);
  if crush <= @CRUSHER_R@ {
    mk = "sb.msg_dumped_crusher";
    if job == 1 { emit("var.set", #{name: "hauled_m3", add: load}); }
  }
  if hollow <= @HOLLOW_R@ {
    mk = "sb.msg_dumped_hollow";
    if job == 3 { emit("var.set", #{name: "filled_m3", add: load}); }
  }
  emit("message.show", #{text: #{key: mk, args: #{m3: load}}, seconds: 3, role: "objective"});
}

// Six times a second: whether the player drives the excavator with its arm out to the side. A
// machine travels with its arm along its line, before it or behind it; more than @ARM_OUT_DEG@
// degrees off that line, on a slope or in a bend, it can go over. The HUD warns while it rolls.
let out = 0;
if variable("phase") == 1 && variable("machine") == "Excavator" {
  let a = facing("Excavator");
  let b = facing("Excavator house");
  let along = abs(a[0] * b[0] + a[1] * b[1] + a[2] * b[2]);
  // It starts at a walking pace and stays until the machine as good as stands.
  let from = if variable("arm_out") == 1 { @ARM_OUT_ENDS@ } else { @ARM_OUT_STARTS@ };
  if along < @ARM_OUT_COS@ && speed("Excavator") > from { out = 1; }
}
if out != variable("arm_out") { emit("var.set", #{name: "arm_out", value: out}); }

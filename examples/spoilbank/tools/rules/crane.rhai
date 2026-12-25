// The crane is there: it sets the machine it was called for on its wheels again, with its arm
// or its body as it was delivered and empty: what it held is not lifted with it. The next
// rule (crane_paid.rhai) sees whether it stands, and pays the crane.
let m = variable("crane_for");
for tool in [m + " bucket", m + " body"] {
  if (tool == "Excavator bucket" || tool == "Dumper body" || tool == "Dumper HD body") && load(tool) > 0.0 {
    emit("entity.remove_component", #{id: tool, type: "load"});
  }
}
emit("vehicle.right", #{entity: m});
emit("var.set", #{name: "crane", value: 2});

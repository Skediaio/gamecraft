// What happens when the game turns. The site opens (Play on the start menu): the player,
// who stands beside the loader in the yard, sits down in it and the working day begins. A
// later turn (back from a paid job's card) seats nobody: the player is where it stood.
if variable("phase") == 1 {
  if variable("begun") == 0 {
    emit("vehicle.enter", #{entity: "Player", vehicle: "Loader"});
    emit("var.set", #{name: "begun", value: 1});
    emit("message.show", #{text: #{key: "sb.msg_welcome"}, seconds: 8, role: "objective"});
  }
}

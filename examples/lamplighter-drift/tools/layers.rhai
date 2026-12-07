// The layers behind the town (README.md, *Parallax*): an orthographic camera has no depth of
// its own, so the far town, the hills and the clouds are slid a share of the camera's travel
// every other tick, the clouds with a slow drift of their own.
const CLOUD_X = @CLOUD_X@;
const CLOUD_Y = @CLOUD_Y@;
let fx = variable("x");
let t = (event.tick - whole(variable("t0"))) * 1.0 / 60.0;
emit("entity.set", #{id: "Far town", position: [@FAR0@ + 0.5 * fx, 16.0, @Z_FAR@]});
emit("entity.set", #{id: "Hills", position: [@HILL0@ + 0.25 * fx, 16.0, @Z_HILL@]});
for i in 0..@NCLOUDS@ {
  let cx = (CLOUD_X[i] + 0.35 * fx + 0.4 * t) % 300.0;
  emit("entity.set", #{id: "Cloud " + text(i + 1), position: [cx - 50.0, CLOUD_Y[i], @Z_CLOUD@]});
}

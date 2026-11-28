// The Node driver of the spike's wasm module, as `cargo xtask wasm-hash` runs its own:
// `wasm-bindgen --target nodejs` output loaded with `require`.
//
//   node run.mjs <bindgen output .js> report <bodies> <origin_m>
//   node run.mjs <bindgen output .js> dump <bodies> <origin_m>
//   node run.mjs <bindgen output .js> timed <bodies> <ticks>
//
// The result goes to standard output; the wall time of the call in milliseconds to standard
// error (the module has no clock).
import { createRequire } from 'node:module';

const [modulePath, command = 'report', a = '200', b = '0'] = process.argv.slice(2);
if (!modulePath) {
  console.error('usage: node run.mjs <module .js> [report|dump|timed] [a] [b]');
  process.exit(2);
}
const mod = createRequire(import.meta.url)(modulePath);
const started = performance.now();
const out =
  command === 'dump'
    ? mod.dump(Number(a), Number(b))
    : command === 'timed'
      ? mod.timed(Number(a), Number(b))
      : mod.report(Number(a), Number(b));
const wall = performance.now() - started;
process.stdout.write(`${out}\n`);
process.stderr.write(`node ${process.version} wall ${wall.toFixed(3)} ms (${command} ${a} ${b})\n`);

// Runs every scripts/test-*.mjs with this node binary, in name order, and stops at
// the first one that fails. `npm test` runs it; no shell loop, so it works on Windows.
import { spawnSync } from "node:child_process";
import { readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const tests = readdirSync(here).filter((name) => /^test-.*\.mjs$/.test(name)).sort();
if (tests.length === 0) {
  console.error("No scripts/test-*.mjs to run.");
  process.exit(1);
}
for (const name of tests) {
  const run = spawnSync(process.execPath, [fileURLToPath(new URL(name, import.meta.url))], {
    cwd: fileURLToPath(new URL("..", import.meta.url)),
    stdio: "inherit",
  });
  if (run.status !== 0) {
    console.error(`${name} failed${run.error ? `: ${run.error.message}` : ""}.`);
    process.exit(run.status || 1);
  }
}
console.log(`All ${tests.length} test scripts passed.`);

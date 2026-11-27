import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const src = fileURLToPath(new URL("../src/", import.meta.url));
function* sources(dir) {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) yield* sources(path);
    else if (/\.(ts|tsx)$/.test(name)) yield path;
  }
}
const misdecoded = [];
for (const path of sources(src)) {
  const text = readFileSync(path, "utf8");
  if (text.includes("Â") || text.includes("�")) misdecoded.push(path.slice(src.length));
}
assert.deepEqual(misdecoded, [], "source text decoded wrongly (a stray U+00C2 or U+FFFD)");
console.log("source text: ok");

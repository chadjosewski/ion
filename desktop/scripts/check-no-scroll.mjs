// Guard: no page scrolls. A scroll class (overflow-auto, overflow-y-scroll, ...) in src/**/*.tsx is allowed
// only in the three places that own a scrolling body, and at most once in ModelList and LogPanel (the list
// body, the log body). Task 10 renames this to test-no-scroll.mjs so `npm test` runs it.
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join, relative } from "node:path";

const root = fileURLToPath(new URL("..", import.meta.url));
const ALLOWED = ["src/components/home/ModelList.tsx", "src/components/LogPanel.tsx", "src/pages/LogWindow.tsx"];
const AT_MOST_ONE = ["src/components/home/ModelList.tsx", "src/components/LogPanel.tsx"];
const SCROLL = /overflow-(?:y-|x-)?(?:auto|scroll)/g;

function walk(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return walk(path);
    return entry.name.endsWith(".tsx") ? [path] : [];
  });
}

const failures = [];
for (const file of walk(join(root, "src"))) {
  const name = relative(root, file).split("\\").join("/");
  const count = (readFileSync(file, "utf8").match(SCROLL) ?? []).length;
  if (count === 0) continue;
  if (!ALLOWED.includes(name)) failures.push(`${name}: ${count} scroll class(es); this file may not scroll`);
  else if (AT_MOST_ONE.includes(name) && count > 1) failures.push(`${name}: ${count} scroll classes; at most 1 allowed`);
}
if (failures.length > 0) {
  console.error(`check-no-scroll failed:\n${failures.map((f) => `  ${f}`).join("\n")}`);
  process.exit(1);
}
console.log("check-no-scroll: no page scrolls.");

// Guard: no page scrolls. A scroll class (overflow-auto, overflow-y-scroll, ...) in src/**/*.tsx is allowed
// only in the three places that own a scrolling body, and at most once in ModelList and LogPanel (the list
// body, the log body). Those two bodies always show their scroll bar (.scroll-shown, src/index.css).
// `npm test` runs it with the other scripts/test-*.mjs.
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join, relative } from "node:path";

const root = fileURLToPath(new URL("..", import.meta.url));
const ALLOWED = ["src/components/home/ModelList.tsx", "src/components/LogPanel.tsx", "src/pages/LogWindow.tsx"];
const AT_MOST_ONE = ["src/components/home/ModelList.tsx", "src/components/LogPanel.tsx"];
const SCROLL = /overflow-(?:y-|x-)?(?:auto|scroll)/g;

// Either property, set in CSS, a Tailwind class or an inline style, switches .scroll-shown's rules off.
const STANDARD_BAR = /scrollbar-(?:color|width)\s*:|scrollbar(?:Color|Width)\b/;

function walk(dir, ext) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return walk(path, ext);
    return ext.test(entry.name) ? [path] : [];
  });
}

const failures = [];
for (const file of walk(join(root, "src"), /\.tsx$/)) {
  const name = relative(root, file).split("\\").join("/");
  const count = (readFileSync(file, "utf8").match(SCROLL) ?? []).length;
  if (count === 0) continue;
  if (!ALLOWED.includes(name)) failures.push(`${name}: ${count} scroll class(es); this file may not scroll`);
  else if (AT_MOST_ONE.includes(name) && count > 1) failures.push(`${name}: ${count} scroll classes; at most 1 allowed`);
}
for (const file of walk(join(root, "src"), /\.(?:tsx?|css)$/)) {
  if (STANDARD_BAR.test(readFileSync(file, "utf8"))) failures.push(`${relative(root, file)}: sets scrollbar-color or scrollbar-width`);
}
for (const name of AT_MOST_ONE) {
  const classes = readFileSync(join(root, name), "utf8").match(/className="[^"]*\boverflow-y-scroll\b[^"]*"/)?.[0] ?? "";
  if (!/\bscroll-shown\b/.test(classes)) failures.push(`${name}: its body must hold overflow-y-scroll and scroll-shown`);
}

// The bar's colours: the thumb stands out from its track by at least 3:1, hovered or not.
const css = readFileSync(join(root, "src/index.css"), "utf8");
const barColour = (part) => new RegExp(`\\.scroll-shown::-webkit-scrollbar-${part} \\{[^}]*background: #([0-9a-f]{6});`).exec(css)?.[1];
const luminance = (hex) => [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
  .map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4))
  .reduce((sum, c, i) => sum + c * [0.2126, 0.7152, 0.0722][i], 0);
const track = barColour("track");
for (const part of ["thumb", "thumb:hover"]) {
  const thumb = barColour(part);
  if (!track || !thumb) failures.push(`src/index.css: no .scroll-shown colour for the track or the ${part}`);
  else if ((luminance(thumb) + 0.05) / (luminance(track) + 0.05) < 3) failures.push(`src/index.css: the ${part} #${thumb} is under 3:1 on its track #${track}`);
}
// A native drop-down in WebKit (Linux, macOS) needs more height than a short window's fields have, so
// index.css draws its own there. Chromium keeps the native one.
if (!/@supports not \(-webkit-app-region: drag\) \{\s*select \{[^}]*appearance: none;[^}]*background-image: url\("data:/.test(css)) {
  failures.push("src/index.css: WebKit's drop-downs are native again, which cuts their text off in a short window");
}
if (failures.length > 0) {
  console.error(`no-scroll guard failed:\n${failures.map((f) => `  ${f}`).join("\n")}`);
  process.exit(1);
}
console.log("no scroll: ok");

// Checks the Rust IPC surface against golden/ipc-surface.json and every
// app.emit("…") call site against golden/event-inventory.json, so a change to
// a command's name, arguments, sync/async or return type, or to an event's
// name or emitting function, shows up as a golden diff. Payload type names in
// the inventory are for review; their wire form is pinned by the event goldens.
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

// Rust sources to read, relative to desktop/. A trailing /** takes every .rs
// file below that folder.
const SOURCES = ["src-tauri/src/lib.rs", "src-tauri/src/commands/**", "src-tauri/src/engine/**"];
// Parameters Tauri fills in itself; they are not IPC arguments.
const INJECTED = new Set(["State", "AppHandle", "Window", "WebviewWindow"]);

const desktop = fileURLToPath(new URL("..", import.meta.url));
const golden = (name) => JSON.parse(readFileSync(join(desktop, "golden", name), "utf8"));

function* rustFiles(dir) {
  for (const name of readdirSync(dir).sort()) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) yield* rustFiles(path);
    else if (name.endsWith(".rs")) yield path;
  }
}

const files = [];
for (const pattern of SOURCES) {
  const paths = pattern.endsWith("/**")
    ? [...rustFiles(join(desktop, pattern.slice(0, -3)))]
    : [join(desktop, pattern)];
  for (const path of paths) {
    const rel = relative(desktop, path).split("\\").join("/");
    // The module path comes from the file's place under its crate's src/.
    const inSrc = rel.slice(rel.lastIndexOf("/src/") + 5).replace(/\.rs$/, "");
    const module = inSrc.split("/").filter((part, i, all) => !(i === all.length - 1 && ["lib", "mod"].includes(part))).join("::");
    files.push({ rel, module, text: readFileSync(path, "utf8").replace(/\r\n/g, "\n") });
  }
}

/** The text from `open` (an opening bracket) to its matching close, exclusive. */
function balanced(text, open) {
  const pairs = { "(": ")", "<": ">", "[": "]" };
  const close = pairs[text[open]];
  let depth = 0;
  for (let i = open; i < text.length; i++) {
    if (text[i] === text[open]) depth++;
    else if (text[i] === close && !(close === ">" && text[i - 1] === "-") && --depth === 0) return text.slice(open + 1, i);
  }
  throw new Error(`unbalanced ${text[open]} at ${open}`);
}

/** Splits on commas outside brackets. */
function topLevel(list) {
  const parts = [];
  let depth = 0;
  let current = "";
  for (const ch of list) {
    if ("<([".includes(ch)) depth++;
    else if (">)]".includes(ch)) depth--;
    if (ch === "," && depth === 0) {
      parts.push(current);
      current = "";
    } else current += ch;
  }
  parts.push(current);
  return parts.map((part) => part.trim()).filter(Boolean);
}

const squash = (text) => text.replace(/\s+/g, " ").trim();

// generate_handler! entries, by command name.
const handlers = files.flatMap(({ text }) =>
  [...text.matchAll(/generate_handler!\s*\[/g)].map((m) => balanced(text, m.index + m[0].length - 1)));
assert.equal(handlers.length, 1, "exactly one generate_handler! list");
const registered = topLevel(handlers[0]).map((path) => path.split("::").at(-1));

// #[tauri::command] functions.
const commands = new Map();
for (const { rel, text } of files) {
  for (const m of text.matchAll(/#\[tauri::command\]\s*(?:#\[[^\]]*\]\s*)*pub(?:\([^)]*\))?\s+(async\s+)?fn\s+(\w+)\s*/g)) {
    let at = m.index + m[0].length;
    if (text[at] === "<") at += balanced(text, at).length + 2;
    const params = balanced(text, at);
    const tail = text.slice(at + params.length + 2, text.indexOf("{", at + params.length + 2));
    const returns = /->/.test(tail) ? squash(tail.replace(/^\s*->/, "").replace(/\bwhere\b[\s\S]*$/, "")) : "()";
    const args = topLevel(params)
      .map((param) => [param.slice(0, param.indexOf(":")), param.slice(param.indexOf(":") + 1)])
      .filter(([, type]) => !INJECTED.has(type.trim().replace(/<[\s\S]*$/, "").split("::").at(-1)))
      .map(([pattern]) => pattern.replace(/^\s*mut\s+/, "").trim());
    assert.ok(!commands.has(m[2]), `${m[2]} is defined twice (${rel})`);
    commands.set(m[2], { name: m[2], async: Boolean(m[1]), args, returns });
  }
}

const surface = golden("ipc-surface.json").commands;
assert.equal(new Set(registered).size, registered.length, "a command is registered twice");
assert.deepEqual(registered, surface.map((c) => c.name), "generate_handler! entries differ from ipc-surface.json");
assert.deepEqual([...commands.keys()].sort(), [...registered].sort(), "#[tauri::command] functions differ from generate_handler!");
for (const expected of surface) {
  assert.deepEqual(commands.get(expected.name), expected, `${expected.name} differs from ipc-surface.json`);
}

// Emit sites: event name and emitting function.
const sites = [];
for (const { rel, module, text } of files) {
  const lines = text.split("\n");
  for (const m of text.matchAll(/\.emit\(\s*"([^"]+)"/g)) {
    const before = text.slice(0, m.index);
    const fn = [...before.matchAll(/\bfn\s+(\w+)/g)].at(-1)?.[1];
    assert.ok(fn, `${rel}: emit of ${m[1]} outside a function`);
    // Inside `impl Type` when that block opened after the last top-level fn.
    const row = before.split("\n").length - 1;
    let type = null;
    for (let i = row; i >= 0; i--) {
      if (/^(pub(\([^)]*\))?\s+)?(async\s+)?fn\s/.test(lines[i])) break;
      const impl = /^impl(?:<[^>]*>)?\s+(?:[\w:]+(?:<[^>]*>)?\s+for\s+)?(\w+)/.exec(lines[i]);
      if (impl) {
        type = impl[1];
        break;
      }
    }
    sites.push({ event: m[1], emitter: [module, type, fn].filter(Boolean).join("::") });
  }
}
const order = (a, b) => (a.event + a.emitter).localeCompare(b.event + b.emitter);
const inventory = golden("event-inventory.json").events;
assert.deepEqual(
  sites.sort(order),
  inventory.map(({ event, emitter }) => ({ event, emitter })).sort(order),
  "emit sites differ from event-inventory.json",
);

console.log(`ipc surface: ok (${surface.length} commands, ${sites.length} emit sites)`);

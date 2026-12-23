// Checks the Rust IPC surface against golden/ipc-surface.json and every
// event emit site against golden/event-inventory.json, so a change to a
// command's name, arguments, sync/async or return type, or to an event's name
// or emitting function, shows up as a golden diff. An emit site is a
// `.emit(IonEvent::Variant(…))` call on an EventSink, whose event name
// comes from `IonEvent::name()`'s match arms. The event payloads' wire form
// is pinned by the event goldens.
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

// Rust sources to read, relative to desktop/. A trailing /** takes every .rs
// file below that folder.
const SOURCES = ["src-tauri/src/**", "crates/ion-llm-core/src/**"];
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

/** `text` with every `//` and `/* *\/` comment blanked out (newlines kept, so
 *  offsets and line numbers stay put). String and character literals are kept. */
function stripComments(text) {
  const out = text.split("");
  const blank = (from, to) => {
    for (let k = from; k < to; k++) if (out[k] !== "\n") out[k] = " ";
  };
  const ident = (ch) => ch !== undefined && /[\w]/.test(ch);
  let i = 0;
  while (i < text.length) {
    const ch = text[i];
    if (ch === "/" && text[i + 1] === "/") {
      const end = text.indexOf("\n", i);
      const stop = end === -1 ? text.length : end;
      blank(i, stop);
      i = stop;
    } else if (ch === "/" && text[i + 1] === "*") {
      // Rust block comments nest.
      let depth = 0;
      let j = i;
      while (j < text.length) {
        if (text[j] === "/" && text[j + 1] === "*") {
          depth++;
          j += 2;
        } else if (text[j] === "*" && text[j + 1] === "/") {
          j += 2;
          if (--depth === 0) break;
        } else j++;
      }
      blank(i, j);
      i = j;
    } else if ((ch === "r" || (ch === "b" && text[i + 1] === "r")) && !ident(text[i - 1])) {
      // A raw string, r"…" or r#"…"#, possibly a byte string (br…).
      const start = ch === "b" ? i + 2 : i + 1;
      let hashes = 0;
      while (text[start + hashes] === "#") hashes++;
      if (text[start + hashes] === '"') {
        const close = '"' + "#".repeat(hashes);
        const end = text.indexOf(close, start + hashes + 1);
        i = end === -1 ? text.length : end + close.length;
      } else i++;
    } else if (ch === '"') {
      let j = i + 1;
      while (j < text.length && text[j] !== '"') j += text[j] === "\\" ? 2 : 1;
      i = j + 1;
    } else if (ch === "'") {
      // A character literal ('x', '\n', '\u{..}'), else a lifetime.
      if (text[i + 1] === "\\") {
        // The escaped character itself may be a quote ('\'').
        const end = text.indexOf("'", i + 3);
        i = end === -1 ? text.length : end + 1;
      } else if (text[i + 2] === "'") i += 3;
      else i++;
    } else i++;
  }
  return out.join("");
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
    files.push({ rel, module, text: stripComments(readFileSync(path, "utf8").replace(/\r\n/g, "\n")) });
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

/** Splits on commas outside brackets; the `>` of `->` closes nothing. */
function topLevel(list) {
  const parts = [];
  let depth = 0;
  let current = "";
  for (let i = 0; i < list.length; i++) {
    const ch = list[i];
    if ("<([".includes(ch)) depth++;
    else if (">)]".includes(ch) && !(ch === ">" && list[i - 1] === "-")) depth--;
    if (ch === "," && depth === 0) {
      parts.push(current);
      current = "";
    } else current += ch;
  }
  parts.push(current);
  return parts.map((part) => part.trim()).filter(Boolean);
}

const squash = (text) => text.replace(/\s+/g, " ").trim();
/** A type as written, with each path reduced to its last segment (`crate::a::B` is `B`). */
const typeText = (text) => squash(text).replace(/(?:\b\w+\s*::\s*)+(\w+)/g, "$1");

// generate_handler! entries, by command name.
const handlers = files.flatMap(({ text }) =>
  [...text.matchAll(/generate_handler!\s*\[/g)].map((m) => balanced(text, m.index + m[0].length - 1)));
assert.equal(handlers.length, 1, "exactly one generate_handler! list");
const registered = topLevel(handlers[0]).map((path) => path.split("::").at(-1).trim());

// #[tauri::command] functions.
const commands = new Map();
for (const { rel, text } of files) {
  for (const m of text.matchAll(/#\[tauri::command\]\s*(?:#\[[^\]]*\]\s*)*pub(?:\([^)]*\))?\s+(async\s+)?fn\s+(\w+)\s*/g)) {
    let at = m.index + m[0].length;
    if (text[at] === "<") at += balanced(text, at).length + 2;
    const params = balanced(text, at);
    const tail = text.slice(at + params.length + 2, text.indexOf("{", at + params.length + 2));
    const returns = /->/.test(tail) ? typeText(tail.replace(/^\s*->/, "").replace(/\bwhere\b[\s\S]*$/, "")) : "()";
    const args = topLevel(params)
      .map((param) => [param.slice(0, param.indexOf(":")), param.slice(param.indexOf(":") + 1)])
      // `&'a mut Window` names Window, as `Window` does.
      .filter(([, type]) => !INJECTED.has(typeText(type).replace(/^&\s*(?:'\w+\s*)?(?:mut\s+)?/, "").replace(/<[\s\S]*$/, "")))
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

// typeText keeps only a path's last segment, so each name in a return type must
// have at most one struct, enum or type definition; otherwise two types could
// share one golden name.
const definitions = new Map();
for (const { rel, text } of files) {
  for (const m of text.matchAll(/\b(?:struct|enum|type)\s+(\w+)/g)) {
    definitions.set(m[1], [...(definitions.get(m[1]) ?? []), rel]);
  }
}
for (const { name, returns } of commands.values()) {
  for (const word of returns.match(/\w+/g) ?? []) {
    const found = definitions.get(word) ?? [];
    assert.ok(found.length <= 1, `${name} returns ${word}, which is defined ${found.length} times: ${found.join(", ")}`);
  }
}

// IonEvent's variants and their event names, from the one file that defines
// the enum: the `IonEvent::Variant(_) => "name"` arms of `name()`.
const eventFiles = files.filter(({ text }) => /\benum\s+IonEvent\b/.test(text));
assert.equal(eventFiles.length, 1, "exactly one enum IonEvent");
const [eventFile] = eventFiles;
const enumAt = /\benum\s+IonEvent\s*\{/.exec(eventFile.text);
assert.ok(enumAt, "enum IonEvent has a body");
const enumBody = eventFile.text.slice(enumAt.index + enumAt[0].length, eventFile.text.indexOf("\n}", enumAt.index));
const variants = [...enumBody.matchAll(/^\s*(\w+)\s*\(/gm)].map((m) => m[1]);
const eventNames = new Map(
  [...eventFile.text.matchAll(/\bIonEvent::(\w+)\s*\(\s*_\s*\)\s*=>\s*"([^"]+)"/g)].map((m) => [m[1], m[2]]));
assert.ok(variants.length > 0, "enum IonEvent has variants");
assert.deepEqual([...eventNames.keys()].sort(), [...variants].sort(), "IonEvent::name() names every variant once");
assert.equal(new Set(eventNames.values()).size, eventNames.size, "two IonEvent variants share an event name");

// Emit sites: event name and emitting function. Every `.emit(` must be one
// of: a sink's `.emit(IonEvent::Variant(`; the downloads `progress.emit(`
// helper, whose own body is a sink emit; a listed wrapping sink passing on,
// unchanged, the event its own `emit` was given, so the code that built the
// event stays its emitter; or the Tauri sink itself, which sends every event
// under its name. No other code emits Tauri events: a string-named
// `.emit("…"` or any `.emit_to(` fails.

// The wrapping sinks: the file, the type of the `impl EventSink for` block,
// and the field whose sink gets the event. Its `fn emit(&self, event: IonEvent)`
// makes exactly one `<receiver>.emit(event)` call and otherwise only borrows
// `event` as `&event`: any other use of the name, a binding included, fails.
const FORWARDING_SINKS = [
  { file: "crates/ion-llm-core/src/commands/models.rs", type: "FollowingSink", receiver: "self.inner" },
];
/** The index of the `}` closing the `{` at `open`; strings and character literals are skipped. */
function blockEnd(text, open) {
  let depth = 0;
  for (let i = open; i < text.length; i++) {
    const ch = text[i];
    if (ch === '"') {
      for (i++; i < text.length && text[i] !== '"'; i += text[i] === "\\" ? 2 : 1);
    } else if (ch === "'" && text[i + 2] === "'") {
      i += 2;
    } else if (ch === "{") {
      depth++;
    } else if (ch === "}" && --depth === 0) {
      return i;
    }
  }
  return text.length;
}

/** The `.emit(` at `index` in file `rel` is a listed sink passing on the event its own `emit` was given. */
function forwardsItsEvent(rel, text, index) {
  for (const { file, type, receiver } of FORWARDING_SINKS) {
    if (rel !== file) continue;
    const impls = new RegExp(String.raw`^impl(?:<[^>\n]*>)?\s+EventSink\s+for\s+${type}\b[^{\n]*\{`, "gm");
    for (const impl of text.matchAll(impls)) {
      const implOpen = impl.index + impl[0].length - 1;
      const implClose = blockEnd(text, implOpen);
      const header = /\bfn\s+emit\s*\(\s*&self\s*,\s*event\s*:\s*IonEvent\s*\)\s*\{/g;
      header.lastIndex = implOpen;
      const fn = header.exec(text);
      if (!fn || fn.index > implClose) continue;
      const open = fn.index + fn[0].length - 1;
      const close = blockEnd(text, open);
      if (index < open || index > close) continue;
      const call = `${receiver}.emit(event)`;
      const at = index - receiver.length;
      if (text.slice(at, at + call.length) !== call || /[\w.$]/.test(text[at - 1])) return false;
      const body = text.slice(open + 1, close);
      const rest = body.slice(0, at - open - 1) + body.slice(at - open - 1 + call.length);
      return !/\bmacro_rules!/.test(body) && !/\bevent\b/.test(rest.replace(/&event\b/g, ""));
    }
  }
  return false;
}

// The rule's own cases: the forwarding sink passes, and nothing shaped like it
// elsewhere, or a sink that sends another event, does.
{
  const file = FORWARDING_SINKS[0].file;
  /** How many `.emit(` calls in `source`, read as file `rel`, the rule accepts. */
  const accepted = (source, rel = file) => {
    const text = stripComments(source);
    return [...text.matchAll(/\.emit\(/g)].filter((m) => forwardsItsEvent(rel, text, m.index)).length;
  };
  const sink = (body) => `impl EventSink for FollowingSink<'_> {\n    fn emit(&self, event: IonEvent) {\n${body}\n    }\n}\n`;
  const forwarding = sink("        {\n            let mut active = self.registry.lock().unwrap();\n            download.follow(&event);\n        }\n        self.inner.emit(event);");
  assert.equal(accepted(forwarding), 1, "the forwarding sink passes");
  assert.equal(accepted(forwarding, "crates/ion-llm-core/src/commands/server.rs"), 0, "only in its listed file");
  assert.equal(accepted(forwarding.replace("FollowingSink", "OtherSink")), 0, "only the listed type");
  const sends = {
    "a new event bound to event": "        let event = IonEvent::DownloadFinished(make());\n        self.inner.emit(event);",
    "a mutable rebinding": "        let mut event = event;\n        event = IonEvent::DownloadCancelled(make());\n        self.inner.emit(event);",
    "a pattern binding": "        if let Some(event) = other() {\n            self.inner.emit(event);\n        }",
    "a closure parameter": "        let send = |event| self.inner.emit(event);\n        send(make());",
    "a match arm": "        match make() {\n            event => self.inner.emit(event),\n        }",
    "a pattern in a match arm": "        match made() {\n            Some(event) => self.inner.emit(event),\n            None => {}\n        }",
    "a guarded match arm": "        match made() {\n            event if ready() => self.inner.emit(event),\n            _ => {}\n        }",
    "a tuple pattern": "        match made() {\n            (event, _) => self.inner.emit(event),\n        }",
    "a second forward": "        self.inner.emit(event);\n        self.inner.emit(event);",
    "a loop variable": "        for event in made() {\n            self.inner.emit(event);\n        }",
    "another receiver": "        self.other.emit(event);",
    "a receiver ending in inner": "        self.not_inner.emit(event);",
    "a macro arm": "        macro_rules! send { ($s:expr) => { $s.emit(event) }; }\n        self.inner.emit(event);",
  };
  for (const [name, body] of Object.entries(sends)) assert.equal(accepted(sink(body)), 0, `the rule refuses ${name}`);
  const after = {
    "an unsafe fn": "unsafe fn sneaky(inner: &dyn EventSink, event: IonEvent) {\n    inner.emit(event);\n}\n",
    "a pub(crate) unsafe fn": "pub(crate) unsafe fn sneaky(inner: &dyn EventSink, event: IonEvent) {\n    inner.emit(event);\n}\n",
    "an extern \"C\" fn": "extern \"C\" fn sneaky(inner: &dyn EventSink, event: IonEvent) {\n    inner.emit(event);\n}\n",
    "a const fn": "const fn sneaky(inner: &dyn EventSink, event: IonEvent) {\n    inner.emit(event);\n}\n",
    "a closure in a const item": "const F: fn(&dyn EventSink, IonEvent) = |inner, event| {\n    inner.emit(event);\n};\n",
    "a closure in a static item": "static F: fn(&dyn EventSink, IonEvent) = |inner, event| {\n    inner.emit(event);\n};\n",
    "a macro_rules! arm": "macro_rules! send {\n    ($s:expr) => {\n        $s.emit(event)\n    };\n}\n",
    "a self.inner forward in another impl": "impl Other {\n    fn emit(&self, event: IonEvent) {\n        self.inner.emit(event);\n    }\n}\n",
  };
  const elsewhere = "impl Other {\n    fn emit(&self, event: IonEvent) {\n        self.inner.emit(event);\n    }\n}\n";
  assert.equal(accepted(sink("        let _ = self;") + elsewhere), 0, "the rule refuses a forward outside the sink's emit");
  for (const [name, code] of Object.entries(after)) {
    assert.equal(accepted(forwarding + code), 1, `the rule refuses ${name} after the forwarding sink`);
  }
}

const sites = [];
for (const { rel, module, text } of files) {
  const lines = text.split("\n");
  const found = [];
  if (rel !== eventFile.rel) {
    for (const m of text.matchAll(/\.emit\(\s*IonEvent::(\w+)\s*\(/g)) {
      assert.ok(eventNames.has(m[1]), `${rel}: an .emit of IonEvent::${m[1]}, which name() does not name`);
      found.push([m.index, eventNames.get(m[1])]);
    }
  }
  // The Tauri sink sends every event under its own name, and does nothing else.
  const tauriSink = rel.endsWith("/tauri_sink.rs");
  if (tauriSink) {
    const emits = [...text.matchAll(/\.emit\(/g)].length;
    const named = [...text.matchAll(/\.emit\(event\.name\(\), &event\)/g)].length;
    assert.ok(emits === 1 && named === 1,
      `${rel}: the Tauri sink must make exactly one .emit(event.name(), &event) call and no other emit`);
  }
  for (const m of text.matchAll(/\.emit\(/g)) {
    const known = found.some(([index]) => index === m.index)
      || /\bprogress$/.test(text.slice(0, m.index))
      || forwardsItsEvent(rel, text, m.index)
      || tauriSink;
    const line = text.slice(0, m.index).split("\n").length;
    assert.ok(known, `${rel}:${line}: an .emit( call that does not send an IonEvent through a sink`);
  }
  for (const m of text.matchAll(/\.emit_to\(/g)) {
    const line = text.slice(0, m.index).split("\n").length;
    assert.fail(`${rel}:${line}: an .emit_to( call; events go through an EventSink`);
  }
  for (const [index, event] of found) {
    const before = text.slice(0, index);
    const fn = [...before.matchAll(/\bfn\s+(\w+)/g)].at(-1)?.[1];
    assert.ok(fn, `${rel}: emit of ${event} outside a function`);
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
    sites.push({ event, emitter: [module, type, fn].filter(Boolean).join("::") });
  }
}
const order = (a, b) => (a.event + a.emitter).localeCompare(b.event + b.emitter);
const inventory = golden("event-inventory.json").events;
assert.deepEqual(sites.sort(order), [...inventory].sort(order), "emit sites differ from event-inventory.json");

console.log(`ipc surface: ok (${surface.length} commands, ${sites.length} emit sites)`);

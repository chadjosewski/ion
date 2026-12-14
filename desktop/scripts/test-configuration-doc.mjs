// SDD-02 FR-17: docs/configuration.md gives every stored field of Settings,
// PathSettings, Preset and PresetStore a row in the table of the file that
// stores it, so a new field cannot ship undocumented. Fields serde skips are
// not stored and need no entry.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const desktop = fileURLToPath(new URL("..", import.meta.url));
const core = join(desktop, "crates", "ion-llm-core", "src");
// A Windows checkout may end its lines with CRLF.
const doc = readFileSync(join(desktop, "..", "docs", "configuration.md"), "utf8").replace(/\r\n/g, "\n");

/** The stored field names of `pub struct name` in `text`. */
function fields(text, name) {
  const start = text.indexOf(`pub struct ${name} {`);
  assert.ok(start >= 0, `struct ${name} found`);
  const body = text.slice(start, text.indexOf("\n}", start));
  const names = [];
  let skipped = false;
  for (const line of body.split("\n").slice(1)) {
    if (/#\[serde\([^)]*\bskip\b(?!_)/.test(line) || /#\[serde\([^)]*\bflatten\b/.test(line)) skipped = true;
    const field = line.match(/^\s*pub(?:\([a-z]+\))?\s+([a-z_0-9]+)\s*:/);
    if (field) {
      if (!skipped) names.push(field[1]);
      skipped = false;
    }
  }
  return names;
}

const read = (...parts) => readFileSync(join(core, ...parts), "utf8");
const settings = read("commands", "settings.rs");
const presets = read("commands", "presets.rs");
const paths = read("paths.rs");
const keys = {
  Settings: fields(settings, "Settings"),
  PathSettings: fields(paths, "PathSettings"),
  Preset: fields(presets, "Preset"),
  PresetStore: fields(presets, "PresetStore"),
  LastUsed: fields(presets, "LastUsed"),
  AdvancedOptions: fields(read("engine", "advanced.rs"), "AdvancedOptions"),
};
assert.ok(keys.Settings.includes("default_host") && !keys.Settings.includes("held_defaults"));
assert.ok(!keys.Preset.includes("other"), "flattened unknown fields are not a key");
// Keys Settings writes besides its struct fields.
keys.Settings.push(...[...settings.matchAll(/^const (?:HERD_DEFAULTS|DEFAULTS_NOTICE): &str = "([a-z_]+)";$/gm)].map((m) => m[1]));
assert.ok(keys.Settings.includes("ion_defaults") && keys.Settings.includes("defaults_notice"));

/** The text of the `## heading` section, up to the next `## ` heading. */
function section(heading) {
  const start = doc.indexOf(`\n## ${heading}\n`);
  assert.ok(start >= 0, `section ${heading} found`);
  const end = doc.indexOf("\n## ", start + 1);
  return doc.slice(start, end < 0 ? doc.length : end);
}

/** The table rows of `text` by each backticked key in their first cell. */
function rows(text) {
  const byKey = new Map();
  for (const line of text.split(/\r?\n/)) {
    const cell = line.match(/^\|([^|]*)\|/);
    if (!cell) continue;
    for (const key of cell[1].matchAll(/`([a-z_0-9]+)`/g)) byKey.set(key[1], line);
  }
  return byKey;
}

// Each stored key has a table row of its own file's section; the keys of
// nested objects appear in the row of the key that holds them.
const settingsRows = rows(section("`settings.json`"));
const pathsRows = rows(section("`paths.json`"));
const presetsRows = rows(section("`presets.json`"));
const where = {
  Settings: (name) => settingsRows.has(name),
  PathSettings: (name) => pathsRows.has(name),
  Preset: (name) => presetsRows.has(name),
  PresetStore: (name) => presetsRows.has(name),
  LastUsed: (name) => presetsRows.get("last_used")?.includes(`\`${name}\``) ?? false,
  AdvancedOptions: (name) => presetsRows.get("advanced")?.includes(`\`${name}\``) ?? false,
};
const missing = Object.entries(keys).flatMap(([struct, names]) =>
  names.filter((name) => !where[struct](name)).map((name) => `${struct}.${name}`),
);
assert.deepEqual(missing, [], "docs/configuration.md documents every stored field in its file's table");
console.log(`configuration doc: ${Object.values(keys).flat().length} fields documented`);

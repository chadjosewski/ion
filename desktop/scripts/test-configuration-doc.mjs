// SDD-02 FR-17: docs/configuration.md names every stored field of Settings,
// PathSettings, Preset and PresetStore, so a new field cannot ship
// undocumented. Fields serde skips are not stored and need no entry.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const desktop = fileURLToPath(new URL("..", import.meta.url));
const core = join(desktop, "crates", "herd-core", "src");
const doc = readFileSync(join(desktop, "..", "docs", "configuration.md"), "utf8");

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
assert.ok(keys.Settings.includes("herd_defaults") && keys.Settings.includes("defaults_notice"));

const missing = Object.entries(keys).flatMap(([struct, names]) =>
  names.filter((name) => !doc.includes(`\`${name}\``)).map((name) => `${struct}.${name}`),
);
assert.deepEqual(missing, [], "docs/configuration.md documents every stored field");
console.log(`configuration doc: ${Object.values(keys).flat().length} fields documented`);

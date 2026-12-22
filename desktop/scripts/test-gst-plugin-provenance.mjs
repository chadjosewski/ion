// The GStreamer plugin record (src-tauri/linux/gst-plugin/provenance.json)
// names the @tauri-apps/cli it was checked against, and scripts/notices stops
// when the installed CLI is another one. Only the release workflow runs the
// notices script, so this check stops a CLI update at review instead of at
// the release tag.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const desktop = fileURLToPath(new URL("..", import.meta.url));
const read = (...parts) => JSON.parse(readFileSync(join(desktop, ...parts), "utf8"));

const gst = read("src-tauri", "linux", "gst-plugin", "provenance.json");
const cli = read("package-lock.json").packages["node_modules/@tauri-apps/cli"];
assert.ok(cli && typeof cli.version === "string", "package-lock.json locks no @tauri-apps/cli");
assert.equal(
  cli.version,
  gst.tauri_cli,
  `@tauri-apps/cli is ${cli.version} in package-lock.json, but gst-plugin/provenance.json was checked against ${gst.tauri_cli}; ` +
    "check which GStreamer plugin that CLI bundles and update the record",
);

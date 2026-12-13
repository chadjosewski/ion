// Checks the packaging configuration (SDD-02 FR-15) against the code it relies
// on: the per-OS bundle targets, the license and notices the bundles carry,
// and that the NSIS hooks name the task, files and folder that task.rs uses,
// so a rename on one side cannot silently break autostart across upgrades.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const desktop = fileURLToPath(new URL("..", import.meta.url));
const tauriDir = join(desktop, "src-tauri");
const read = (...parts) => readFileSync(join(...parts), "utf8");
const json = (name) => JSON.parse(read(tauriDir, name));

// Shared bundle fields.
const base = json("tauri.conf.json");
assert.equal(base.version, undefined, "tauri.conf.json must read the version from Cargo.toml");
assert.equal(base.identifier, "io.github.cjosewski.herd");
assert.equal(base.bundle.publisher, "Chad Josewski");
for (const field of ["copyright", "shortDescription", "longDescription", "category", "homepage", "licenseFile"]) {
  assert.ok(typeof base.bundle[field] === "string" && base.bundle[field].trim(), `bundle.${field} is set`);
}
assert.equal(resolve(tauriDir, base.bundle.licenseFile), resolve(desktop, "..", "LICENSE"));
assert.ok(existsSync(resolve(tauriDir, base.bundle.licenseFile)), "the license file exists");
const resources = Object.entries(base.bundle.resources ?? {});
assert.deepEqual(
  resources.map(([from, to]) => [resolve(tauriDir, from), to]),
  [[resolve(desktop, "..", "THIRD-PARTY-NOTICES.md"), "THIRD-PARTY-NOTICES.md"]],
  "the bundles carry the root THIRD-PARTY-NOTICES.md",
);

// Per-OS targets: a platform file replaces the targets array whole.
const windows = json("tauri.windows.conf.json");
assert.deepEqual(windows.bundle.targets, ["nsis"]);
assert.equal(windows.bundle.windows.nsis.installMode, "currentUser");
const hooksPath = join(tauriDir, windows.bundle.windows.nsis.installerHooks);
assert.ok(existsSync(hooksPath), "the NSIS hooks file exists");
const macos = json("tauri.macos.conf.json");
assert.deepEqual(macos.bundle.targets, ["app", "dmg"]);
assert.equal(macos.bundle.macOS.signingIdentity, "-", "macOS builds are ad-hoc signed");
const linux = json("tauri.linux.conf.json");
assert.deepEqual(linux.bundle.targets, ["deb", "rpm"]);

// The hooks and task.rs agree on the task name, the saved files and folder,
// and the escaping of the executable path in the saved definition.
const hooks = readFileSync(hooksPath, "utf8");
const task = read(desktop, "crates", "herd-core", "src", "task.rs");
assert.match(task, /format!\("Herd Server \(\{username\}\)"\)/);
assert.match(hooks, /StrCpy \$R1 "Herd Server \(\$R1\)"/);
assert.match(hooks, /ReadEnvStr \$R1 USERNAME/);
assert.match(task, /\$env:USERNAME/, "task.rs names the task after USERNAME");
for (const file of ["autostart.json", "autostart-task.xml"]) {
  assert.ok(task.includes(`"${file}"`), `task.rs writes ${file}`);
  assert.ok(hooks.includes(`\${HERD_DATA_DIR}\\${file}`), `the hooks read ${file}`);
}
assert.ok(hooks.includes('!define HERD_DATA_DIR "$LOCALAPPDATA\\com.herd.app"'));
assert.match(read(desktop, "crates", "herd-core", "src", "paths", "data_root.rs"), /config_local_dir\(\)/);
assert.match(task, /<Command>\{executable\}<\/Command>/, "the saved definition holds the command on one element");
assert.match(task, /\.replace\('&', "&amp;"\)/);
assert.match(task, /\.replace\('\\'', "&apos;"\)/);
assert.match(hooks, /"&" "&amp;" "\+"/);
assert.match(hooks, /"'" "&apos;" "\+"/);
for (const hook of ["NSIS_HOOK_PREUNINSTALL", "NSIS_HOOK_POSTINSTALL"]) {
  assert.match(hooks, new RegExp(`^!macro ${hook}$`, "m"), `${hook} is defined`);
}
assert.match(hooks, /'\/end \/tn "\$R1"'/);
assert.match(hooks, /'\/delete \/tn "\$R1" \/f'/);
assert.match(hooks, /'\/create \/xml "\$\{HERD_DATA_DIR\}\\autostart-task\.xml" \/tn "\$R1" \/f'/);
// The hooks never delete Herd's data files: a later install restores autostart.
assert.doesNotMatch(hooks, /^\s*(Delete|RMDir)\b/im);

console.log("release packaging: ok");

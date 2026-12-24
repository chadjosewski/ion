// Checks the packaging configuration (SDD-02 FR-15): the per-OS bundle targets,
// the license and notices the bundles carry, and the NSIS hooks. That the hooks
// and task.rs agree, so a rename on one side cannot silently break autostart
// across upgrades, is checked by the cargo tests in task.rs, which read the hooks.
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
// The brand is written "ion". productName names the window's app, the NSIS
// install folder, uninstall entry, Start menu shortcut and installer file, and
// the macOS .app and dmg; Windows and APFS ignore the case of v0.1.0's "Ion".
assert.equal(base.productName, "ion");
assert.deepEqual(base.app.windows.map((window) => window.title), ["ion"]);
assert.equal(base.identifier, "io.github.cjosewski.ion-llm");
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
// The setup file and the uninstaller carry the app's own icon. Without these
// keys NSIS shows its stock icons, and the uninstaller does not follow the
// installer's icon; the bundler fails if the path does not resolve.
const nsisIcon = windows.bundle.windows.nsis.installerIcon;
assert.equal(nsisIcon, "icons/icon.ico", "the setup file carries the ion icon");
assert.equal(windows.bundle.windows.nsis.uninstallerIcon, nsisIcon, "the uninstaller carries the same icon");
assert.ok(base.bundle.icon.includes(nsisIcon), "the NSIS icon is one of the app's icons");
const ico = readFileSync(join(tauriDir, nsisIcon));
assert.ok(
  ico.length >= 6 && ico.readUInt16LE(0) === 0 && ico.readUInt16LE(2) === 1 && ico.readUInt16LE(4) >= 1,
  "the NSIS icon is an .ico file",
);
const hooksPath = join(tauriDir, windows.bundle.windows.nsis.installerHooks);
assert.ok(existsSync(hooksPath), "the NSIS hooks file exists");
const macos = json("tauri.macos.conf.json");
assert.deepEqual(macos.bundle.targets, ["app", "dmg"]);
assert.equal(macos.bundle.macOS.signingIdentity, "-", "macOS builds are ad-hoc signed");
// Info.plist's LSMinimumSystemVersion matches the aarch64 binary's minos.
assert.equal(macos.bundle.macOS.minimumSystemVersion, "11.0");
const linux = json("tauri.linux.conf.json");
assert.deepEqual(linux.bundle.targets, ["deb", "rpm"]);
// Tauri names the deb and rpm package after productName; the Linux file sets
// ion-llm, so the package is not "ion" (Ubuntu 22.04 has an unrelated ion),
// and the desktop template keeps the menu entry's name "ion".
assert.equal(linux.productName, "ion-llm");
// Both packages install the AppStream metainfo, so software centres list ion.
const metainfoPath = "/usr/share/metainfo/io.github.cjosewski.ion-llm.metainfo.xml";
for (const pkg of ["deb", "rpm"]) {
  assert.equal(linux.bundle.linux[pkg].desktopTemplate, "linux/ion-llm.desktop");
  assert.deepEqual(linux.bundle.linux[pkg].files, { [metainfoPath]: "linux/io.github.cjosewski.ion-llm.metainfo.xml" });
}
const desktopEntry = read(desktop, "src-tauri", "linux", "ion-llm.desktop");
assert.match(desktopEntry, /^Name=ion$/m);
assert.match(desktopEntry, /^Exec=\{\{exec\}\}$/m);
const metainfo = read(desktop, "src-tauri", "linux", "io.github.cjosewski.ion-llm.metainfo.xml");
assert.match(metainfo, /<component type="desktop-application">/);
assert.match(metainfo, /<name>ion<\/name>/);
assert.match(metainfo, new RegExp(`<id>${json("tauri.conf.json").identifier.replaceAll(".", "\\.")}</id>`));
assert.match(metainfo, /<launchable type="desktop-id">ion-llm\.desktop<\/launchable>/);
assert.match(metainfo, new RegExp(`<summary>${json("tauri.conf.json").bundle.shortDescription}</summary>`));

// The names the hooks use for the task, ion's record and its folder.
// scripts/test-installer-hooks.mjs runs the hooks.
const hooks = readFileSync(hooksPath, "utf8");
assert.match(hooks, /StrCpy \$R1 "ion Server \(\$R1\)"/);
assert.match(hooks, /ReadEnvStr \$R1 USERNAME/);
// On purpose a check of task.rs's text: the name comes from a PowerShell script,
// and a test of its answer would have to start PowerShell.
const task = read(desktop, "crates", "ion-llm-core", "src", "task.rs");
assert.match(task, /\$env:USERNAME/, "task.rs names the task after USERNAME");
assert.ok(hooks.includes("${ION_DATA_DIR}\\autostart.json"), "the hooks look for ion's record");
assert.ok(hooks.includes('!define ION_DATA_DIR "$LOCALAPPDATA\\com.ion-llm.app"'));
// The body of `!macro name`, up to its !macroend.
const macro = (name) => {
  const match = hooks.match(new RegExp(`^!macro ${name}\\r?\\n([\\s\\S]*?)^!macroend`, "m"));
  assert.ok(match, `${name} is defined`);
  return match[1];
};
// The uninstaller's "ion is running" check runs between these two hooks and
// can stop the uninstall, so the task is only ended before it (its launcher is
// ion-llm.exe too) and deleted after it, once the uninstall goes on.
const operations = (name) => [...macro(name).matchAll(/!insertmacro ION_TASK "[^"]+" (\w+)/g)].map((match) => match[1]);
assert.deepEqual(operations("NSIS_HOOK_PREUNINSTALL"), ["end"], "the task survives an uninstall the running check stops");
assert.deepEqual(operations("NSIS_HOOK_POSTUNINSTALL"), ["remove"]);
assert.deepEqual(operations("NSIS_HOOK_POSTINSTALL"), ["restore"]);
// The taskbar keeps the last version's icon until Windows hears that icons
// changed, so every install says so, outside the check for a recorded task.
assert.match(macro("NSIS_HOOK_POSTINSTALL"), /!insertmacro ION_END\r?\n\s*!insertmacro ION_REFRESH_ICONS\r?\n$/);
assert.match(macro("ION_REFRESH_ICONS"), /SHChangeNotify\(i 0x08000000, i 0x1000, p 0, p 0\)/);
// The hooks never delete ion's data files: a later install restores autostart.
assert.doesNotMatch(hooks, /^\s*(Delete|RMDir)\b/im);

console.log("release packaging: ok");

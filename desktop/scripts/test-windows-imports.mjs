// Tests scripts/check-windows-imports.mjs on small PE images built here: the
// Universal CRT passes, each Visual C++ redistributable or debug runtime DLL
// fails, load-time or delay-loaded, an image it cannot read fails instead of
// passing, and so does the command line run through a junction or symlink.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { importedDlls, importProblems, NOT_IN_WINDOWS } from "./check-windows-imports.mjs";

const script = fileURLToPath(new URL("check-windows-imports.mjs", import.meta.url));

/** A PE32+ image with one section holding the import and delay-import tables. */
function image({ imports = [], delayed = [], delayedByAddress = false }) {
  const headers = 0x200;
  const rva = 0x1000;
  // The old delay-import format stores 32-bit addresses, so it needs a low base.
  const imageBase = delayedByAddress ? 0x400000n : 0x140000000n;
  const section = Buffer.alloc(0x400);
  let names = 0x200;
  const place = (dll) => {
    const at = names;
    names += section.write(`${dll}\0`, at, "latin1");
    return rva + at;
  };
  imports.forEach((dll, i) => {
    section.writeUInt32LE(rva + 0x180, i * 20); // OriginalFirstThunk
    section.writeUInt32LE(place(dll), i * 20 + 12);
    section.writeUInt32LE(rva + 0x1c0, i * 20 + 16); // FirstThunk
  });
  delayed.forEach((dll, i) => {
    const at = 0x100 + i * 32;
    const name = place(dll);
    section.writeUInt32LE(delayedByAddress ? 0 : 1, at);
    section.writeUInt32LE(delayedByAddress ? Number(imageBase) + name : name, at + 4);
  });
  const head = Buffer.alloc(headers);
  head.write("MZ", 0, "latin1");
  head.writeUInt32LE(0x40, 0x3c);
  head.write("PE\0\0", 0x40, "latin1");
  head.writeUInt16LE(0x8664, 0x44);
  head.writeUInt16LE(1, 0x46);
  head.writeUInt16LE(240, 0x54);
  const optional = 0x58;
  head.writeUInt16LE(0x20b, optional);
  head.writeBigUInt64LE(imageBase, optional + 24);
  head.writeUInt32LE(16, optional + 108);
  head.writeUInt32LE(rva, optional + 112 + 8);
  head.writeUInt32LE(imports.length * 20 + 20, optional + 112 + 12);
  if (delayed.length > 0) {
    head.writeUInt32LE(rva + 0x100, optional + 112 + 13 * 8);
    head.writeUInt32LE(delayed.length * 32 + 32, optional + 112 + 13 * 8 + 4);
  }
  const table = optional + 240;
  head.write(".idata", table, "latin1");
  head.writeUInt32LE(section.length, table + 8);
  head.writeUInt32LE(rva, table + 12);
  head.writeUInt32LE(section.length, table + 16);
  head.writeUInt32LE(headers, table + 20);
  return Buffer.concat([head, section]);
}

const ucrt = ["KERNEL32.dll", "api-ms-win-crt-runtime-l1-1-0.dll", "api-ms-win-crt-heap-l1-1-0.dll", "ucrtbase.dll"];

// The Universal CRT and system DLLs pass, and every name is read.
assert.deepEqual(importedDlls(image({ imports: ucrt })), ucrt);
assert.deepEqual(importProblems(image({ imports: ucrt })).problems, []);
for (const dll of [
  "ucrtbase.dll", "UCRTBASE.DLL", "api-ms-win-crt-stdio-l1-1-0.dll", "msvcrt.dll", "msvcp_win.dll",
  "mfplat.dll", "mf.dll", "mfreadwrite.dll", "mfcore.dll", "MFCaptureEngine.dll", "mfcsubs.dll",
]) {
  assert.deepEqual(importProblems(image({ imports: ["kernel32.dll", dll] })).problems, [], dll);
}

// Each redistributable or debug runtime DLL fails, in any case and with any suffix.
for (const dll of [
  "MSVCP140.dll", "msvcp140_1.dll", "msvcp140d.dll", "VCRUNTIME140.dll", "vcruntime140_1.dll", "vcruntime140d.dll",
  "concrt140.dll", "vccorlib140.dll", "vcomp140.dll", "VCOMP140D.DLL", "msvcr120.dll", "msvcr100d.dll", "MSVCR90.dll",
  "mfc140u.dll", "mfcm140.dll", "vcamp140.dll", "ucrtbased.dll",
]) {
  const { problems } = importProblems(image({ imports: [...ucrt, dll] }));
  assert.deepEqual(problems, [`imports ${dll}, ${NOT_IN_WINDOWS}`], dll);
}

// Delay-loaded imports count too, in both descriptor formats.
for (const delayedByAddress of [false, true]) {
  const built = image({ imports: ucrt, delayed: ["user32.dll", "MSVCP140.dll"], delayedByAddress });
  assert.deepEqual(importedDlls(built), [...ucrt, "user32.dll", "MSVCP140.dll"]);
  assert.equal(importProblems(built).problems.length, 1);
}

// An image it cannot read, or an import table without kernel32, fails.
assert.match(importProblems(Buffer.from("not an executable")).problems[0], /not a readable PE image/);
const truncated = image({ imports: ucrt }).subarray(0, 0x300);
assert.match(importProblems(truncated).problems[0], /not a readable PE image/);
assert.match(importProblems(image({ imports: ["user32.dll"] })).problems[0], /no import of kernel32\.dll/);
assert.match(importProblems(image({ imports: [] })).problems[0], /no import of kernel32\.dll among 0 imports/);

// The command line exits 1 on a redistributable import and 0 without one.
const folder = mkdtempSync(join(tmpdir(), "ion-imports-"));
try {
  const good = join(folder, "good.exe");
  const bad = join(folder, "bad.exe");
  writeFileSync(good, image({ imports: ucrt }));
  writeFileSync(bad, image({ imports: [...ucrt, "MSVCP140.dll"] }));
  const pass = spawnSync(process.execPath, [script, good], { encoding: "utf8" });
  assert.equal(pass.status, 0, pass.stderr);
  const fail = spawnSync(process.execPath, [script, good, bad], { encoding: "utf8" });
  assert.equal(fail.status, 1);
  assert.match(fail.stderr, /bad\.exe: imports MSVCP140\.dll/);
  const missing = spawnSync(process.execPath, [script, join(folder, "missing.exe")], { encoding: "utf8" });
  assert.equal(missing.status, 1);
  assert.equal(spawnSync(process.execPath, [script], { encoding: "utf8" }).status, 2);
  // Run through a junction (Windows) or symlink to a copy of the script, it still checks.
  const real = join(folder, "real");
  mkdirSync(real);
  copyFileSync(script, join(real, "check-windows-imports.mjs"));
  const linked = join(folder, "linked");
  symlinkSync(real, linked, process.platform === "win32" ? "junction" : "dir");
  const viaLink = spawnSync(process.execPath, [join(linked, "check-windows-imports.mjs"), bad], { encoding: "utf8" });
  assert.equal(viaLink.status, 1, viaLink.stdout);
  assert.match(viaLink.stderr, /bad\.exe: imports MSVCP140\.dll/);
} finally {
  rmSync(folder, { recursive: true, force: true });
}

console.log("check-windows-imports: all checks passed.");

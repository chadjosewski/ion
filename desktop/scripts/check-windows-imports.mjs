// Checks that a Windows executable loads no Visual C++ redistributable DLL, so
// ion starts on a PC without the Visual C++ runtime. It reads the PE import and
// delay-import tables itself, with no external tools, and fails on any import
// of a Visual C++ redistributable or debug-only runtime DLL: msvcp, msvcr,
// vcruntime, concrt, vccorlib, vcomp, vcamp, mfc and mfcm followed by a version
// number (msvcp140.dll, vcruntime140_1d.dll, mfc140u.dll), and ucrtbased.dll.
// The Universal CRT (api-ms-win-crt-*.dll, ucrtbase.dll), msvcrt.dll,
// msvcp_win.dll and Media Foundation (mfplat.dll, mfcore.dll), which ship with
// Windows 10 and 11, are allowed. A few versioned names Windows also keeps for
// old programs and the .NET Framework (msvcp60.dll, mfc42.dll,
// msvcp110_win.dll, *_clr0400.dll) are refused too; ion has no use for them.
// CI runs it on the release ion-llm.exe; release.yml on the exe that goes into
// the NSIS installer.
//
// Run from anywhere: node desktop/scripts/check-windows-imports.mjs <exe>...
// It prints each executable's imports, then each problem, and exits 1 on any.
import { readFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

// The Visual C++ redistributable's DLLs and the debug-only runtime, by name.
// Each family needs its version number: Windows itself has msvcrt.dll,
// msvcp_win.dll and Media Foundation's mf*.dll.
export const REDISTRIBUTABLE = /^((msvcp|msvcr|vcruntime|concrt|vccorlib|vcomp|vcamp|mfc|mfcm)\d.*|ucrtbased)\.dll$/i;

// Why a matching import fails.
export const NOT_IN_WINDOWS =
  "which Windows does not include; only the Visual C++ runtime or developer tools install it";

const IMPORT_DIRECTORY = 1;
const DELAY_IMPORT_DIRECTORY = 13;

/** The names of the DLLs a PE image imports, load-time and delay-loaded. Throws on anything it cannot read. */
export function importedDlls(image) {
  const fail = (why) => {
    throw new Error(`not a readable PE image: ${why}`);
  };
  const u16 = (at) => (at + 2 <= image.length ? image.readUInt16LE(at) : fail(`offset ${at} is past the end`));
  const u32 = (at) => (at + 4 <= image.length ? image.readUInt32LE(at) : fail(`offset ${at} is past the end`));
  if (image.length < 0x40 || u16(0) !== 0x5a4d) fail("no MZ header");
  const pe = u32(0x3c);
  if (u32(pe) !== 0x4550) fail("no PE signature");
  const sections = u16(pe + 6);
  const optional = pe + 24;
  const optionalSize = u16(pe + 20);
  const magic = u16(optional);
  if (magic !== 0x10b && magic !== 0x20b) fail(`unknown optional header magic 0x${magic.toString(16)}`);
  const wide = magic === 0x20b;
  const imageBase = wide ? Number(image.readBigUInt64LE(optional + 24)) : u32(optional + 28);
  const directoryCount = u32(optional + (wide ? 108 : 92));
  const directories = optional + (wide ? 112 : 96);
  const table = optional + optionalSize;
  const spans = [];
  for (let i = 0; i < sections; i++) {
    const at = table + i * 40;
    spans.push({ virtualSize: u32(at + 8), rva: u32(at + 12), rawSize: u32(at + 16), raw: u32(at + 20) });
  }
  const offset = (rva) => {
    const span = spans.find((s) => rva >= s.rva && rva < s.rva + Math.max(s.virtualSize, s.rawSize));
    if (!span || rva - span.rva >= span.rawSize) fail(`RVA 0x${rva.toString(16)} is in no section's file data`);
    return span.raw + (rva - span.rva);
  };
  const name = (rva) => {
    const start = offset(rva);
    const end = image.indexOf(0, start);
    if (end < 0 || end - start > 260) fail(`unterminated DLL name at RVA 0x${rva.toString(16)}`);
    return image.toString("latin1", start, end);
  };
  const directory = (index) =>
    index < directoryCount ? { rva: u32(directories + index * 8), size: u32(directories + index * 8 + 4) } : { rva: 0 };

  const names = [];
  const imports = directory(IMPORT_DIRECTORY);
  if (imports.rva === 0) fail("no import directory");
  for (let at = offset(imports.rva); ; at += 20) {
    const fields = [0, 4, 8, 12, 16].map((field) => u32(at + field));
    if (fields.every((field) => field === 0)) break;
    names.push(name(fields[3]));
  }
  const delayed = directory(DELAY_IMPORT_DIRECTORY);
  if (delayed.rva !== 0) {
    for (let at = offset(delayed.rva); ; at += 32) {
      const fields = [0, 4, 8, 12, 16, 20, 24, 28].map((field) => u32(at + field));
      if (fields.every((field) => field === 0)) break;
      // Attribute bit 0 marks RVAs; without it the old format stores addresses.
      names.push(name(fields[0] & 1 ? fields[1] : fields[1] - imageBase));
    }
  }
  return names;
}

/** What is wrong with an image's imports: unreadable, implausible, or a redistributable DLL. */
export function importProblems(image) {
  let names;
  try {
    names = importedDlls(image);
  } catch (error) {
    return { names: [], problems: [error.message] };
  }
  const problems = names
    .filter((dll) => REDISTRIBUTABLE.test(dll))
    .map((dll) => `imports ${dll}, ${NOT_IN_WINDOWS}`);
  // Every Windows executable imports kernel32; a table without it was misread.
  if (!names.some((dll) => dll.toLowerCase() === "kernel32.dll")) {
    problems.push(`no import of kernel32.dll among ${names.length} imports; the table was misread`);
  }
  return { names, problems };
}

/** Whether node runs this file itself, also through a symlink or junction. */
function runDirectly() {
  try {
    return realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url));
  } catch {
    return false;
  }
}

if (runDirectly()) {
  const files = process.argv.slice(2);
  if (files.length === 0) {
    console.error("usage: node desktop/scripts/check-windows-imports.mjs <exe>...");
    process.exit(2);
  }
  let failed = false;
  for (const file of files) {
    let image;
    try {
      image = readFileSync(file);
    } catch (error) {
      console.error(`${file}: ${error.message}`);
      failed = true;
      continue;
    }
    const { names, problems } = importProblems(image);
    console.log(`${file} imports: ${names.join(", ") || "(none read)"}`);
    for (const problem of problems) console.error(`${file}: ${problem}`);
    failed ||= problems.length > 0;
  }
  if (failed) process.exit(1);
  console.log("No Visual C++ redistributable DLL is imported.");
}

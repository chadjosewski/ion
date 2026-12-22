// Runs the NSIS installer hooks (src-tauri/windows/hooks.nsh) in a harness built
// with the makensis that Tauri's bundler downloads, and skips where it is missing.
//
// The harness cannot reach a real task or ion's real data. The first check below
// proves that the hooks run one program only: this folder's ion-llm.exe or its
// copy. Here that folder is a temporary one, whose ion-llm.exe is a stub that
// writes down how it was called and exits with the code a test asks for. The data
// folder is a temporary one too. No ion build, installer or schtasks runs.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const hooksPath = fileURLToPath(new URL("../src-tauri/windows/hooks.nsh", import.meta.url));
const hookCode = readFileSync(hooksPath, "utf8").replace(/^\s*;.*$/gm, "");
const programs = hookCode.match(/^.*(?:exec|schtasks|powershell|CreateProcess|un\.|Call ).*$/gim).map((line) => line.trim());
assert.deepEqual(programs, [
  `nsExec::Exec /TIMEOUT=\${ION_TASK_TIMEOUT} '"\${EXE}" --installer-task \${OPERATION} "$INSTDIR\\\${MAINBINARYNAME}.exe"'`,
  "System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, p 0, p 0)'",
], "the hooks run one program, in one place");
const asked = [...hookCode.matchAll(/!insertmacro ION_TASK "([^"]+)" (\w+)/g)].map((match) => match.slice(1));
assert.deepEqual(asked, [
  ["${ION_TASK_COPY}", "end"],
  ["${ION_TASK_COPY}", "remove"],
  ["$INSTDIR\\${MAINBINARYNAME}.exe", "restore"],
]);
assert.match(hookCode, /!define ION_TASK_COPY "\$PLUGINSDIR\\ion-task-helper\.exe"/);
assert.equal(hookCode.match(/\$LOCALAPPDATA/g).length, 1, "the data folder is named once, in ION_DATA_DIR");

const makensis = join(process.env.LOCALAPPDATA ?? "", "tauri", "NSIS", "makensis.exe");
if (process.platform !== "win32" || !existsSync(makensis)) {
  console.log("installer hooks: harness skipped, Tauri's makensis is not here");
  process.exit(0);
}

const root = mkdtempSync(join(tmpdir(), "ion-hooks-"));
try {
  // An install folder that needs its quotes, as a user's folder can.
  const app = join(root, "O'Neil & Co", "ion");
  const data = join(root, "data");
  const log = join(root, "log.txt");
  const exe = join(app, "ion-llm.exe");
  const record = join(data, "autostart.json");
  const stub = join(root, "stub.exe");
  const harness = join(root, "harness.exe");
  for (const folder of [app, data, join(root, "temp")]) mkdirSync(folder, { recursive: true });

  const build = (name, script) => {
    const source = join(root, `${name}.nsi`);
    writeFileSync(source, `\ufeff${script}`);
    const run = spawnSync(makensis, ["-V2", "-WX", source], { encoding: "utf8" });
    assert.equal(run.status, 0, `${name}.nsi compiles:\n${run.stdout}${run.stderr}`);
  };
  const head = (outFile) => `Unicode true
RequestExecutionLevel user
SilentInstall silent
OutFile "${outFile}"
Name "ion hooks test"
!include LogicLib.nsh
!include WordFunc.nsh
!macro LOG TEXT
  FileOpen $9 "${log}" a
  FileSeek $9 0 END
  FileWriteUTF16LE $9 \`\${TEXT}$\\n\`
  FileClose $9
!macroend
`;
  build("stub", `${head(stub)}
Section
  !insertmacro LOG \`$EXEFILE $CMDLINE\`
  \${WordFind} "$CMDLINE" "--installer-task " "+2" $1
  \${WordFind} "$1" " " "+1" $1
  ReadEnvStr $2 "ION_STUB_$1"
  \${If} $2 == "hang"
    Sleep 20000
  \${EndIf}
  SetErrorLevel $2
SectionEnd
`);
  build("harness", `${head(harness)}
!define MAINBINARYNAME "ion-llm"
!define ION_DATA_DIR "${data}"
; Read at run time: short only where a test's stub hangs, so a busy machine passes.
!define ION_TASK_TIMEOUT $8
!macro ION_DETAIL TEXT
  !insertmacro LOG \`detail: \${TEXT}\`
!macroend
!include "${hooksPath}"
Section
  StrCpy $INSTDIR "${app}"
  StrCpy $R1 "kept 1"
  StrCpy $R2 "kept 2"
  ReadEnvStr $0 ION_FLOW
  ReadEnvStr $8 ION_TIMEOUT
  \${If} $0 == "install"
    !insertmacro NSIS_HOOK_POSTINSTALL
  \${Else}
    ; Tauri's Section Uninstall: the hook, the running check, the files, the hook.
    !insertmacro NSIS_HOOK_PREUNINSTALL
    \${If} $0 == "cancelled"
      Quit
    \${EndIf}
    Delete "$INSTDIR\\\${MAINBINARYNAME}.exe"
    !insertmacro NSIS_HOOK_POSTUNINSTALL
  \${EndIf}
  \${If} \${Errors}
  \${OrIf} "$R1$R2" != "kept 1kept 2"
    !insertmacro LOG "the hooks changed the installer's state"
  \${EndIf}
SectionEnd
`);

  /** Runs one flow; returns the stub's calls and the detail lines. `codes` maps an operation to its exit code. */
  const flow = (name, codes = {}, { recorded = true, installed = true } = {}) => {
    rmSync(log, { force: true });
    rmSync(exe, { force: true });
    rmSync(record, { force: true });
    if (installed) copyFileSync(stub, exe);
    if (recorded) writeFileSync(record, "{}");
    const run = spawnSync(harness, [], {
      env: {
        ...process.env, USERNAME: "fixture", TEMP: join(root, "temp"), TMP: join(root, "temp"), ION_FLOW: name,
        ION_TIMEOUT: Object.values(codes).includes("hang") ? "2000" : "60000",
        ...Object.fromEntries(Object.entries(codes).map(([operation, code]) => [`ION_STUB_${operation}`, String(code)])),
      },
    });
    assert.equal(run.error, undefined);
    const lines = existsSync(log) ? readFileSync(log, "utf16le").split("\n").filter(Boolean) : [];
    assert.ok(!lines.some((line) => line.includes("changed the installer's state")), name);
    assert.equal(existsSync(exe), installed && name !== "uninstall", `${name} leaves the files to the installer`);
    return {
      calls: lines.filter((line) => !line.startsWith("detail: ")).map((line) => {
        const [, file, operation, target] = line.match(/^(\S+) .* --installer-task (\w+) "(.+)"$/);
        assert.equal(target, exe, "the hooks name this folder's ion-llm.exe");
        return `${file} ${operation}`;
      }),
      details: lines.filter((line) => line.startsWith("detail: ")).map((line) => line.slice(8)),
    };
  };
  const end = "ion-task-helper.exe end";
  const remove = "ion-task-helper.exe remove";
  const restore = "ion-llm.exe restore";
  const task = '"ion Server (fixture)"';

  // A fresh install, and an uninstall without auto-start, ask nothing and say nothing.
  for (const name of ["install", "uninstall"]) {
    assert.deepEqual(flow(name, {}, { recorded: false }), { calls: [], details: [] });
  }
  // An upgrade or an uninstall with ion's own task.
  assert.deepEqual(flow("uninstall"), {
    calls: [end, remove],
    details: [`Stopped the sign-in task ${task}.`, `Removed the sign-in task ${task}.`],
  });
  assert.deepEqual(flow("install"), { calls: [restore], details: [`Restored the sign-in task ${task}.`] });
  // A cancelled uninstall only stops the task; ion and its task stay.
  assert.deepEqual(flow("cancelled").calls, [end]);
  // No task, or another copy's: nothing to say.
  assert.deepEqual(flow("uninstall", { end: 10, remove: 10 }).details, []);
  assert.deepEqual(flow("install", { restore: 10 }).details, []);

  // Any other answer changes nothing more, goes on, and says what to do.
  const says = (details, ...parts) => {
    for (const part of [task, ...parts]) assert.ok(details.at(-1).includes(part), `${details.at(-1)} says ${part}`);
  };
  const unread = "could not be checked, so it was left as it is";
  for (const [code, uninstallSays, installSays] of [
    [11, "is not the one ion installed, so it was left as it is", "is not the one ion installed, so it was left as it is"],
    [13, "Windows did not remove", "could not be restored"],
    // Unreadable, a crash, and an ion-llm.exe that does not know the mode.
    [12, unread, unread],
    [-1073741819, unread, unread],
    [2, unread, unread],
    ["hang", unread, unread],
  ]) {
    const gone = flow("uninstall", { end: code, remove: code });
    assert.deepEqual(gone.calls, [end, remove]);
    assert.equal(gone.details[0], `Did not stop the sign-in task ${task}.`);
    says(gone.details, uninstallSays, "Windows Task Scheduler");
    const back = flow("install", { restore: code });
    assert.deepEqual(back.calls, [restore]);
    says(back.details, installSays, "ion's Settings, Auto-start on login");
  }
  // An ion-llm.exe that is gone or blocked cannot be asked.
  const missing = flow("uninstall", {}, { installed: false });
  assert.deepEqual(missing.calls, []);
  says(missing.details, unread, "Windows Task Scheduler");
} finally {
  rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}

console.log("installer hooks: ok");

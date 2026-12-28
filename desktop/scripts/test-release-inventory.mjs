// Tests scripts/release-inventory.mjs: each build leg's installers get their
// published names, each leg and the merged release hold exactly the expected
// installers, and qualification.md lists their digests from SHA256SUMS.txt.
// Also checks the script's names against the Tauri files, release.yml and the
// v0.2.0 release.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { ENVIRONMENTS, installers, NOTICES, publishInstallers, SUMS, TARGETS, tauriInstallers } from "./release-inventory.mjs";

const desktop = fileURLToPath(new URL("..", import.meta.url));
const script = fileURLToPath(new URL("release-inventory.mjs", import.meta.url));
const root = mkdtempSync(join(tmpdir(), "ion-release-inventory-"));
const WINDOWS = "x86_64-pc-windows-msvc";
const MACOS = "aarch64-apple-darwin";
const LINUX = "x86_64-unknown-linux-gnu";

let count = 0;
/** A new folder holding `files`, each with its own content. */
function folder(...files) {
  const path = join(root, `f${++count}`);
  mkdirSync(path);
  for (const name of files) writeFileSync(join(path, name), `${name}\n`);
  return path;
}
const run = (...args) => spawnSync(process.execPath, [script, ...args], { encoding: "utf8" });
const check = (version, target, ...folders) =>
  run("check", "--version", version, ...(target ? ["--target", target] : []), ...folders);
const rename = (version, target, path) => run("rename", "--version", version, "--target", target, path);
/** A folder's files and their contents; `folder` gives each file its first name as content. */
const contents = (path) =>
  Object.fromEntries(readdirSync(path).sort().map((name) => [name, readFileSync(join(path, name), "utf8").trim()]));
/** Runs a check that must fail with exactly these problems. */
function fails(result, ...problems) {
  assert.equal(result.status, 1, result.stdout);
  assert.deepEqual(result.stderr.trim().split(/\r?\n/), problems);
}

try {
  // Tauri's names: v0.2.0's assets, which were published under them, Tauri's
  // product names and release.yml's matrix.
  assert.deepEqual(tauriInstallers("0.2.0").sort(), [
    "ion-llm-0.2.0-1.x86_64.rpm",
    "ion-llm_0.2.0_amd64.deb",
    "ion_0.2.0_aarch64.dmg",
    "ion_0.2.0_x64-setup.exe",
  ]);
  const product = (name) => JSON.parse(readFileSync(join(desktop, "src-tauri", name), "utf8")).productName;
  for (const name of [...tauriInstallers("1.0.0", WINDOWS), ...tauriInstallers("1.0.0", MACOS)]) {
    assert.ok(name.startsWith(`${product("tauri.conf.json")}_1.0.0_`), name);
  }
  for (const name of tauriInstallers("1.0.0", LINUX)) {
    assert.match(name, new RegExp(`^${product("tauri.linux.conf.json")}[-_]1\\.0\\.0[-_]`));
  }
  // The published names: a "v" before the version, and nothing else changed.
  assert.deepEqual(installers("0.3.0"), [
    "ion_v0.3.0_x64-setup.exe",
    "ion_v0.3.0_aarch64.dmg",
    "ion-llm_v0.3.0_amd64.deb",
    "ion-llm-v0.3.0-1.x86_64.rpm",
  ]);
  for (const version of ["0.3.0", "0.3.0-rc.1"]) {
    for (const target of Object.keys(TARGETS)) {
      assert.deepEqual(
        installers(version, target),
        tauriInstallers(version, target).map((name) => name.replace(version, `v${version}`)),
      );
    }
  }
  const workflow = readFileSync(join(desktop, "..", ".github", "workflows", "release.yml"), "utf8");
  const matrix = [...workflow.matchAll(/^\s+target: (\S+)\r?\n\s+bundles: (\S+)\r?$/gm)].map((m) => [m[1], m[2]]);
  assert.deepEqual(Object.fromEntries(matrix), {
    [WINDOWS]: "nsis",
    [MACOS]: "app,dmg",
    [LINUX]: "deb,rpm",
  });
  assert.deepEqual(matrix.map(([target]) => target).sort(), Object.keys(TARGETS).sort());
  // release.yml runs each command of the script, and renames before it checks.
  for (const command of [
    'release-inventory.mjs rename --version "$VERSION" --target "$TARGET" release',
    'release-inventory.mjs check --version "$VERSION" --target "$TARGET" release',
    'release-inventory.mjs check --version "$VERSION" bundles/* notices',
    'release-inventory.mjs qualification --version "$VERSION" --tag "$TAG"',
  ]) {
    assert.ok(workflow.includes(`node desktop/scripts/${command}`), `release.yml runs ${command}`);
  }
  assert.ok(workflow.indexOf("release-inventory.mjs rename ") < workflow.indexOf("release-inventory.mjs check "));

  // A build leg gives Tauri's files their published names; the contents stay.
  for (const version of ["0.3.0", "0.3.0-rc.1"]) {
    for (const target of Object.keys(TARGETS)) {
      const built = tauriInstallers(version, target);
      const published = installers(version, target);
      const leg = folder(...built);
      const result = rename(version, target, leg);
      assert.equal(result.status, 0, result.stderr);
      assert.equal(result.stdout.trim(), built.map((name, i) => `Renamed ${name} to ${published[i]}.`).join("\n"));
      assert.deepEqual(contents(leg), Object.fromEntries(published.map((name, i) => [name, built[i]]).sort()));
      assert.equal(check(version, target, leg).status, 0);
      // A second rename finds nothing of Tauri's, and changes nothing.
      const again = rename(version, target, leg);
      assert.equal(again.status, 1);
      assert.deepEqual(readdirSync(leg).sort(), [...published].sort());
    }
  }
  {
    // Every refusal comes before the first rename: the folder stays as it was.
    const tauriDeb = "ion-llm_0.3.0_amd64.deb";
    const tauriRpm = "ion-llm-0.3.0-1.x86_64.rpm";
    const tauriExe = "ion_0.3.0_x64-setup.exe";
    const refuses = (target, files, ...problems) => {
      const leg = folder(...files);
      const before = contents(leg);
      fails(rename("0.3.0", target, leg), ...problems);
      assert.deepEqual(contents(leg), before);
    };
    refuses(LINUX, [tauriDeb], `Missing ${tauriRpm}.`);
    refuses(
      LINUX,
      [tauriDeb, "ion-llm-0.2.0-1.x86_64.rpm"],
      `Unexpected ion-llm-0.2.0-1.x86_64.rpm: expected ${tauriRpm}; this is not version 0.3.0.`,
      `Missing ${tauriRpm}.`,
    );
    refuses(
      LINUX,
      [tauriDeb, "ion-llm-0.3.0-1.aarch64.rpm"],
      `Unexpected ion-llm-0.3.0-1.aarch64.rpm: expected ${tauriRpm}; this is not the x86_64 build.`,
      `Missing ${tauriRpm}.`,
    );
    refuses(LINUX, [tauriDeb, tauriRpm, "notes.txt"], "Unexpected notes.txt: it is not one of the release files.");
    // Already renamed: alone, one of the two, and beside Tauri's file, which
    // a rename would overwrite.
    const renamed = `Unexpected ion_v0.3.0_x64-setup.exe: it already has the published name; expected Tauri's name, ${tauriExe}.`;
    refuses(WINDOWS, ["ion_v0.3.0_x64-setup.exe"], renamed, `Missing ${tauriExe}.`);
    refuses(WINDOWS, ["ion_v0.3.0_x64-setup.exe", tauriExe], renamed);
    refuses(
      LINUX,
      [tauriDeb, "ion-llm-v0.3.0-1.x86_64.rpm"],
      `Unexpected ion-llm-v0.3.0-1.x86_64.rpm: it already has the published name; expected Tauri's name, ${tauriRpm}.`,
      `Missing ${tauriRpm}.`,
    );
    refuses(
      WINDOWS,
      ["ion_v0.2.0_x64-setup.exe"],
      `Unexpected ion_v0.2.0_x64-setup.exe: expected ${tauriExe}; this is not version 0.3.0.`,
      `Missing ${tauriExe}.`,
    );
    // A folder with a published name is in the way too.
    const blocked = folder(tauriExe);
    mkdirSync(join(blocked, "ion_v0.3.0_x64-setup.exe"));
    fails(rename("0.3.0", WINDOWS, blocked), `${blocked}/ion_v0.3.0_x64-setup.exe is not a file.`);
    assert.ok(existsSync(join(blocked, tauriExe)));
    // The OS refuses the second rename: the first is undone.
    const leg = folder(tauriDeb, tauriRpm);
    const before = contents(leg);
    const problems = publishInstallers(leg, "0.3.0", LINUX, (from, to) => {
      if (from.endsWith(".rpm")) throw new Error("EBUSY: busy");
      renameSync(from, to);
    });
    assert.deepEqual(problems, [`Could not rename ${tauriRpm} to ion-llm-v0.3.0-1.x86_64.rpm: EBUSY: busy`]);
    assert.deepEqual(contents(leg), before);
  }

  // A build leg: all correct passes, for each target.
  for (const target of Object.keys(TARGETS)) {
    const result = check("0.3.0", target, folder(...installers("0.3.0", target)));
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, new RegExp(`^ion 0\\.3\\.0 for ${target}: `));
  }
  // A prerelease keeps its version in every name, as Tauri 2.13's bundlers do.
  assert.equal(check("0.3.0-rc.1", LINUX, folder("ion-llm_v0.3.0-rc.1_amd64.deb", "ion-llm-v0.3.0-rc.1-1.x86_64.rpm")).status, 0);

  const deb = "ion-llm_v0.3.0_amd64.deb";
  const rpm = "ion-llm-v0.3.0-1.x86_64.rpm";
  // Missing.
  fails(check("0.3.0", LINUX, folder(deb)), `Missing ${rpm}.`);
  // Duplicate: a second deb beside the right one.
  fails(
    check("0.3.0", LINUX, folder(deb, "ion-llm_v0.2.0_amd64.deb", rpm)),
    `Unexpected ion-llm_v0.2.0_amd64.deb: a second .deb beside ${deb}.`,
  );
  // Extra: another target's installer, and a file that is no installer.
  fails(
    check("0.3.0", LINUX, folder(deb, rpm, "ion_v0.3.0_x64-setup.exe", "notes.txt")),
    "Unexpected ion_v0.3.0_x64-setup.exe: it is not one of the release files.",
    "Unexpected notes.txt: it is not one of the release files.",
  );
  // Wrong version.
  fails(
    check("0.3.0", LINUX, folder("ion-llm_v0.2.9_amd64.deb", rpm)),
    `Unexpected ion-llm_v0.2.9_amd64.deb: expected ${deb}; this is not version 0.3.0.`,
    `Missing ${deb}.`,
  );
  fails(
    check("0.3.0", WINDOWS, folder("ion_v0.3.0-rc.1_x64-setup.exe")),
    "Unexpected ion_v0.3.0-rc.1_x64-setup.exe: expected ion_v0.3.0_x64-setup.exe; this is not version 0.3.0.",
    "Missing ion_v0.3.0_x64-setup.exe.",
  );
  // Wrong architecture.
  fails(
    check("0.3.0", MACOS, folder("ion_v0.3.0_x64.dmg")),
    "Unexpected ion_v0.3.0_x64.dmg: expected ion_v0.3.0_aarch64.dmg; this is not the aarch64 build.",
    "Missing ion_v0.3.0_aarch64.dmg.",
  );
  fails(
    check("0.3.0", LINUX, folder("ion-llm_v0.3.0_arm64.deb", "ion-llm-v0.2.0-1.aarch64.rpm")),
    `Unexpected ion-llm-v0.2.0-1.aarch64.rpm: expected ${rpm}; this is not version 0.3.0 and not the x86_64 build.`,
    `Unexpected ion-llm_v0.3.0_arm64.deb: expected ${deb}; this is not the amd64 build.`,
    `Missing ${deb}.`,
    `Missing ${rpm}.`,
  );
  // Tauri's name, not renamed: refused as such, not as another version.
  fails(
    check("0.3.0", LINUX, folder("ion-llm_0.3.0_amd64.deb", rpm)),
    `Unexpected ion-llm_0.3.0_amd64.deb: it still has Tauri's name; expected the published name, ${deb}.`,
    `Missing ${deb}.`,
  );
  fails(
    check("0.3.0", MACOS, folder("ion_0.3.0_x64.dmg")),
    "Unexpected ion_0.3.0_x64.dmg: expected ion_v0.3.0_aarch64.dmg; this is not the aarch64 build.",
    "Missing ion_v0.3.0_aarch64.dmg.",
  );
  // Empty, and a folder inside the folder.
  const empty = folder();
  fails(check("0.3.0", LINUX, empty), `There are no files in ${empty}; expected ${deb}, ${rpm}.`);
  const nested = folder(deb, rpm);
  mkdirSync(join(nested, "rpm"));
  fails(check("0.3.0", LINUX, nested), `${nested}/rpm is not a file.`);
  // A file named as a folder: one artifact downloaded by pattern has no folder of its own.
  fails(check("0.3.0", LINUX, join(nested, deb)), `${join(nested, deb)} is not a folder.`);
  fails(check("0.3.0", LINUX, join(nested, "absent")), `${join(nested, "absent")} is not a folder.`);

  // The merged release: each leg's folder and the notices job's.
  const legs = () => [
    folder(...installers("0.3.0", WINDOWS)),
    folder(...installers("0.3.0", MACOS)),
    folder(...installers("0.3.0", LINUX)),
    folder(NOTICES),
  ];
  {
    const result = check("0.3.0", undefined, ...legs());
    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stdout.trim(), `ion 0.3.0: ${installers("0.3.0").join(", ")}, ${NOTICES}.`);
  }
  {
    const [windows, macos, , notices] = legs();
    fails(check("0.3.0", undefined, windows, macos, notices), `Missing ${deb}.`, `Missing ${rpm}.`);
  }
  {
    // A leg that kept Tauri's name, alone and beside the published one.
    const [windows, , linux, notices] = legs();
    const dmg = "ion_v0.3.0_aarch64.dmg";
    const unrenamed = `Unexpected ion_0.3.0_aarch64.dmg: it still has Tauri's name; expected the published name, ${dmg}.`;
    fails(check("0.3.0", undefined, windows, folder("ion_0.3.0_aarch64.dmg"), linux, notices), unrenamed, `Missing ${dmg}.`);
    fails(check("0.3.0", undefined, windows, folder("ion_0.3.0_aarch64.dmg", dmg), linux, notices), unrenamed);
  }
  {
    // The same name from two legs, which a merged download would overwrite.
    const [windows, macos, linux, notices] = legs();
    const again = folder(deb);
    fails(check("0.3.0", undefined, windows, macos, linux, notices, again), `${deb} is in both ${linux} and ${again}.`);
  }
  {
    const [windows, macos, linux] = legs();
    fails(check("0.3.0", undefined, windows, macos, linux, folder(NOTICES, SUMS)), `Unexpected ${SUMS}: it is not one of the release files.`);
    fails(check("0.3.0", undefined, windows, macos, linux), `Missing ${NOTICES}.`);
  }
  {
    const [windows, macos, linux, notices] = legs();
    fails(
      check("0.3.1", undefined, windows, macos, linux, notices),
      ...installers("0.3.0").map((name) => {
        const want = name.replace("0.3.0", "0.3.1");
        return [name, `Unexpected ${name}: expected ${want}; this is not version 0.3.1.`];
      })
        .sort(([a], [b]) => (a < b ? -1 : 1))
        .map(([, line]) => line),
      ...installers("0.3.1").map((name) => `Missing ${name}.`),
    );
  }
  {
    const [one, two] = [folder(), folder()];
    fails(
      check("0.3.0", undefined, one, two),
      `There are no files in ${one}, ${two}; expected ${[...installers("0.3.0"), NOTICES].join(", ")}.`,
    );
  }

  // qualification.md: the digests are SHA256SUMS.txt's, and every environment has an empty row.
  const sha = (text) => createHash("sha256").update(text).digest("hex");
  const release = folder(...installers("0.3.0"), NOTICES);
  const sums = [...installers("0.3.0"), NOTICES].map((name) => `${sha(`${name}\n`)}  ${name}\n`).join("");
  writeFileSync(join(release, SUMS), sums);
  const qualify = (dir, ...extra) =>
    run("qualification", "--version", "0.3.0", "--tag", "v0.3.0", "--commit", "abc123", "--run", "https://example.invalid/run/1", ...extra, dir);
  {
    const result = qualify(release);
    assert.equal(result.status, 0, result.stderr);
    const text = result.stdout;
    assert.match(text, /^# ion 0\.3\.0 qualification\n\nTag v0\.3\.0, commit abc123, built by https:\/\/example\.invalid\/run\/1\.\n/);
    const listed = [...text.matchAll(/^\| (\S+) \| `([0-9a-f]{64})` \|$/gm)].map((m) => [m[1], m[2]]);
    assert.deepEqual(listed, installers("0.3.0").map((name) => [name, sha(`${name}\n`)]));
    const rows = [...text.matchAll(/^\| ([^|]+) \| (\S+) \| (\S+) \| \| \| \|$/gm)].map((m) => m.slice(1, 4));
    const exe = "ion_v0.3.0_x64-setup.exe";
    assert.deepEqual(rows, [
      ["Windows, clean PC: no developer tools, no VC++ runtime", "windows-clean.md", exe],
      ["Windows, standard account on the workstation", "windows-standard-account.md", exe],
      ["Windows, administrator on the workstation", "windows-workstation.md", exe],
      ["Ubuntu GNOME: deb, terminal install, app-menu start, user service", "ubuntu-gnome.md", deb],
      ["Fedora: rpm", "fedora.md", rpm],
      ["macOS: dmg", "macos.md", "ion_v0.3.0_aarch64.dmg"],
    ]);
    assert.equal(rows.length, ENVIRONMENTS.length);
    // Each row's checklist exists and the checklist README lists it.
    const gates = join(desktop, "..", "docs", "gates", "P5-04");
    const index = readFileSync(join(gates, "README.md"), "utf8");
    for (const [, checklist] of ENVIRONMENTS) {
      assert.ok(existsSync(join(gates, checklist)), `docs/gates/P5-04/${checklist} exists`);
      assert.ok(index.includes(`| [${checklist}](${checklist}) |`), `the checklist README lists ${checklist}`);
    }
    assert.match(text, /Promoting the draft/);
  }
  {
    // sha256sum's binary-mode lines are read too.
    const dir = folder();
    writeFileSync(join(dir, SUMS), sums.replaceAll("  ", " *"));
    assert.equal(qualify(dir).status, 0);
  }
  {
    // SHA256SUMS.txt must list exactly the release files, in its own format.
    const dir = folder();
    fails(qualify(dir), `${dir} has no ${SUMS}.`);
    writeFileSync(join(dir, SUMS), sums.split("\n").filter((line) => !line.endsWith(rpm)).join("\n"));
    fails(qualify(dir), `Missing ${rpm}.`);
    writeFileSync(join(dir, SUMS), `${sums}${sha("x")}  extra.exe\n`);
    fails(qualify(dir), "Unexpected extra.exe: a second .exe beside ion_v0.3.0_x64-setup.exe.");
    writeFileSync(join(dir, SUMS), `${sums}${sha("x")}  ${deb}\n`);
    fails(qualify(dir), `${SUMS} lists ${deb} twice.`);
    writeFileSync(join(dir, SUMS), sums.replace(deb, "ion-llm_0.3.0_amd64.deb"));
    fails(
      qualify(dir),
      `Unexpected ion-llm_0.3.0_amd64.deb: it still has Tauri's name; expected the published name, ${deb}.`,
      `Missing ${deb}.`,
    );
    writeFileSync(join(dir, SUMS), `${sums}not a digest  ${deb}\n`);
    fails(qualify(dir), `${SUMS} has a line that is not "<sha256>  <file>": not a digest  ${deb}`);
  }

  // Run through a junction (Windows) or a symlink to the scripts folder, the
  // script still checks: an empty folder fails, it does not exit 0 unchecked.
  {
    const link = join(root, "linked-scripts");
    let linked = true;
    try {
      symlinkSync(dirname(script), link, process.platform === "win32" ? "junction" : "dir");
    } catch (error) {
      linked = false;
      console.log(`release inventory: skipped the linked run, the OS refused the link (${error.code}).`);
    }
    if (linked) {
      const result = spawnSync(process.execPath, [join(link, "release-inventory.mjs"), "check", "--version", "0.3.0", "--target", LINUX, empty], { encoding: "utf8" });
      assert.equal(result.status, 1, `through a link: ${result.stdout}${result.stderr}`);
      assert.match(result.stderr, /^There are no files in /);
    }
  }

  // Bad arguments and bad values.
  for (const args of [
    [],
    ["check", "--version", "0.3.0"],
    ["check", empty],
    ["check", "--version", "0.3.0", "--tag", "v0.3.0", empty],
    ["check", "--version", "0.3.0", "--target", empty],
    ["rename", "--version", "0.3.0", empty],
    ["rename", "--target", LINUX, empty],
    ["rename", "--version", "0.3.0", "--target", LINUX, empty, empty],
    ["qualification", "--version", "0.3.0", release],
    ["qualification", "--version", "0.3.0", "--tag", "v0.3.0", "--commit", "abc", "--run", "u", release, release],
    ["publish", "--version", "0.3.0", release],
  ]) {
    assert.equal(run(...args).status, 2, args.join(" "));
  }
  fails(check("0.3", LINUX, empty), "0.3 is not a SemVer version.");
  fails(rename("0.3", LINUX, empty), "0.3 is not a SemVer version.");
  fails(check("0.3.0", "x86_64-apple-darwin", empty), `x86_64-apple-darwin is not a release target; the targets are ${Object.keys(TARGETS).join(", ")}.`);
} finally {
  rmSync(root, { recursive: true, force: true });
}

console.log("release inventory: ok");

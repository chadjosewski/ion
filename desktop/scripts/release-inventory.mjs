// Checks a release's files and writes its qualification.md.
// .github/workflows/release.yml runs it:
//
//   check --version X.Y.Z --target <triple> <folder>
//     after each build leg: the folder holds exactly that target's installers
//   check --version X.Y.Z <folder>...
//     before the draft: the build legs' and the notices job's folders hold,
//     between them, exactly every target's installers and THIRD-PARTY-NOTICES.md,
//     and no file name is in two of them
//   qualification --version X.Y.Z --tag vX.Y.Z --commit <sha> --run <url> <folder>
//     prints qualification.md from the folder's SHA256SUMS.txt, which must list
//     exactly those files: each installer's SHA-256 and an empty row for each
//     environment the release must pass in (docs/gates/P5-04/README.md)
//
// Each problem goes to stderr and the exit status is 1; bad arguments exit 2.
import { existsSync, readdirSync, readFileSync, realpathSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

// The file names Tauri gives each target's bundles: productName (tauri.conf.json,
// and tauri.linux.conf.json on Linux), the version, and Tauri's word for the
// architecture. scripts/test-release-inventory.mjs checks them against the
// Tauri files, release.yml's matrix and the v0.2.0 release.
export const TARGETS = {
  "x86_64-pc-windows-msvc": [(version) => `ion_${version}_x64-setup.exe`],
  "aarch64-apple-darwin": [(version) => `ion_${version}_aarch64.dmg`],
  "x86_64-unknown-linux-gnu": [(version) => `ion-llm_${version}_amd64.deb`, (version) => `ion-llm-${version}-1.x86_64.rpm`],
};

// The notices job's file, attached beside the installers.
export const NOTICES = "THIRD-PARTY-NOTICES.md";

// The environments every release is checked in, the checklist in
// docs/gates/P5-04/ that fills each row, and the installer each uses.
export const ENVIRONMENTS = [
  ["Windows, clean PC: no developer tools, no VC++ runtime", "windows-clean.md", ".exe"],
  ["Windows, standard account on the workstation", "windows-standard-account.md", ".exe"],
  ["Windows, administrator on the workstation", "windows-workstation.md", ".exe"],
  ["Ubuntu GNOME: deb, terminal install, app-menu start, user service", "ubuntu-gnome.md", ".deb"],
  ["Fedora: rpm", "fedora.md", ".rpm"],
  ["macOS: dmg", "macos.md", ".dmg"],
];

export const SUMS = "SHA256SUMS.txt";

const SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?$/;
const ARCH = /_(x64)-setup\.exe$|_(aarch64)\.dmg$|_(amd64)\.deb$|\.(x86_64)\.rpm$/;

/** The installers of `target`, or of every target when it is undefined. */
export function installers(version, target) {
  const targets = target === undefined ? Object.keys(TARGETS) : [target];
  return targets.flatMap((name) => TARGETS[name].map((file) => file(version)));
}

/**
 * Problems with a release's files, as sentences; empty when they are right.
 * `folders` maps each folder's name to its entries, `{ name, file }`, where
 * `file` is false for anything that is not a regular file. With a target the
 * folders must hold its installers; without one, every target's and the notices.
 */
export function inventoryProblems(folders, version, target) {
  if (!SEMVER.test(version ?? "")) return [`${version} is not a SemVer version.`];
  if (target !== undefined && !Object.hasOwn(TARGETS, target)) {
    return [`${target} is not a release target; the targets are ${Object.keys(TARGETS).join(", ")}.`];
  }
  const expected = installers(version, target);
  if (target === undefined) expected.push(NOTICES);
  const problems = [];
  const seen = new Map();
  for (const [folder, entries] of Object.entries(folders)) {
    for (const { name, file } of entries) {
      if (!file) {
        problems.push(`${folder}/${name} is not a file.`);
      } else if (seen.has(name)) {
        problems.push(`${name} is in both ${seen.get(name)} and ${folder}.`);
      } else {
        seen.set(name, folder);
      }
    }
  }
  const names = [...seen.keys()];
  if (names.length === 0 && problems.length === 0) {
    return [`There are no files in ${Object.keys(folders).join(", ")}; expected ${expected.join(", ")}.`];
  }
  const kind = (name) => name.match(/\.[^.]+$/)?.[0] ?? name;
  for (const name of names.filter((name) => !expected.includes(name)).sort()) {
    const same = expected.filter((want) => kind(want) === kind(name));
    let why = "it is not one of the release files";
    if (same.length > 0 && same.every((want) => names.includes(want))) {
      why = `a second ${kind(name)} beside ${same.join(", ")}`;
    } else if (same.length > 0) {
      const differs = [];
      if (!same.some((want) => name.includes(versionPart(want, version)))) differs.push(`version ${version}`);
      const arches = same.map((want) => want.match(ARCH).slice(1).find(Boolean));
      if (!arches.some((arch) => name.includes(arch))) differs.push(`the ${arches.join(" or ")} build`);
      why = `expected ${same.join(", ")}${differs.length ? `; this is not ${differs.join(" and not ")}` : ""}`;
    }
    problems.push(`Unexpected ${name}: ${why}.`);
  }
  for (const want of expected.filter((want) => !names.includes(want))) {
    problems.push(`Missing ${want}.`);
  }
  return problems;
}

/** The version in an expected name with the characters around it, e.g. `_0.3.0_`. */
function versionPart(name, version) {
  const at = name.indexOf(version);
  return name.slice(at - 1, at + version.length + 1);
}

/** The entries of each folder, for inventoryProblems. */
export function readFolders(paths) {
  return Object.fromEntries(
    paths.map((path) => [
      path,
      readdirSync(path, { withFileTypes: true }).map((entry) => ({ name: entry.name, file: entry.isFile() })),
    ]),
  );
}

/**
 * The digests in a sha256sum file, as a Map from file name to digest, or a
 * problem sentence when a line is not `<digest>  <name>` or `<digest> *<name>`.
 */
export function parseSums(text) {
  const digests = new Map();
  for (const line of text.split(/\r?\n/).filter(Boolean)) {
    const match = line.match(/^([0-9a-f]{64}) [ *](.+)$/);
    if (!match) return `${SUMS} has a line that is not "<sha256>  <file>": ${line}`;
    if (digests.has(match[2])) return `${SUMS} lists ${match[2]} twice.`;
    digests.set(match[2], match[1]);
  }
  return digests;
}

/** qualification.md, from the installers' digests. */
export function qualification({ version, tag, commit, run, digests }) {
  const files = installers(version);
  const rows = ENVIRONMENTS.map(([environment, checklist, kind]) => {
    const file = files.find((name) => name.endsWith(kind));
    return `| ${environment} | ${checklist} | ${file} | | | |`;
  });
  return [
    `# ion ${version} qualification`,
    "",
    `Tag ${tag}, commit ${commit}, built by ${run}.`,
    "",
    "The draft is published only when every environment row below says `pass`,",
    "or `exception:` with the reason and who approved it, for the installer with",
    "the SHA-256 listed here. A result for another version or another digest does",
    'not count. How a row is filled in: "Promoting the draft" in',
    "docs/gates/P5-04/README.md of the tagged source.",
    "",
    "## Installers",
    "",
    "An installer deleted from the draft keeps its row here, with `(removed from",
    "the draft)` after its name; SHA256SUMS.txt is not changed.",
    "",
    "| File | SHA-256 |",
    "| --- | --- |",
    ...files.map((name) => `| ${name} | \`${digests.get(name)}\` |`),
    "",
    "## Environments",
    "",
    "Each row is filled from one run of its checklist in docs/gates/P5-04/.",
    "Result: `pass`, `fail`, or `exception: <reason>, approved by <name>`.",
    "SHA-256 checked: the first 12 characters of the digest the run computed for",
    "its download.",
    "",
    "| Environment | Checklist | Installer | Result | SHA-256 checked | Date (UTC) |",
    "| --- | --- | --- | --- | --- | --- |",
    ...rows,
    "",
  ].join("\n");
}

const USAGE = `usage: node desktop/scripts/release-inventory.mjs check --version X.Y.Z [--target <triple>] <folder>...
       node desktop/scripts/release-inventory.mjs qualification --version X.Y.Z --tag vX.Y.Z --commit <sha> --run <url> <folder>`;

/** The command, its options and its folders, or null when the arguments are wrong. */
export function parseArgs(args) {
  const [command, ...rest] = args;
  const allowed = { check: ["version", "target"], qualification: ["version", "tag", "commit", "run"] }[command];
  if (!allowed) return null;
  const options = {};
  const folders = [];
  for (let i = 0; i < rest.length; i++) {
    if (!rest[i].startsWith("--")) {
      folders.push(rest[i]);
      continue;
    }
    const key = rest[i].slice(2);
    const value = rest[++i];
    if (!allowed.includes(key) || !value || Object.hasOwn(options, key)) return null;
    options[key] = value;
  }
  const required = command === "check" ? ["version"] : allowed;
  if (required.some((key) => !options[key]) || folders.length === 0) return null;
  if (command === "qualification" && folders.length !== 1) return null;
  return { command, options, folders };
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
  const parsed = parseArgs(process.argv.slice(2));
  if (!parsed) {
    console.error(USAGE);
    process.exit(2);
  }
  const { command, options, folders } = parsed;
  const notFolders = folders.filter((path) => !statSync(path, { throwIfNoEntry: false })?.isDirectory());
  let problems = notFolders.map((path) => `${path} is not a folder.`);
  let digests;
  if (problems.length === 0 && command === "check") {
    problems = inventoryProblems(readFolders(folders), options.version, options.target);
  } else if (problems.length === 0) {
    const sums = join(folders[0], SUMS);
    digests = existsSync(sums) ? parseSums(readFileSync(sums, "utf8")) : `${folders[0]} has no ${SUMS}.`;
    problems =
      typeof digests === "string"
        ? [digests]
        : inventoryProblems({ [SUMS]: [...digests.keys()].map((name) => ({ name, file: true })) }, options.version);
  }
  if (problems.length > 0) {
    for (const problem of problems) console.error(problem);
    process.exit(1);
  }
  if (command === "qualification") {
    process.stdout.write(qualification({ ...options, digests }));
  } else {
    const files = [...installers(options.version, options.target), ...(options.target ? [] : [NOTICES])];
    console.log(`ion ${options.version}${options.target ? ` for ${options.target}` : ""}: ${files.join(", ")}.`);
  }
}

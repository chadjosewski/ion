// Checks that Herd has one version (SDD-02 FR-16). The Cargo workspace's
// [workspace.package] version in desktop/Cargo.toml is the source: every
// package takes it with `version.workspace = true`, tauri.conf.json and the
// per-OS files Tauri merges over it set no version of their own, and desktop/package.json and package-lock.json carry the
// same value. With `--tag vX.Y.Z` it also checks that the tag names that
// version and that CHANGELOG.md has its dated section, `## [X.Y.Z] -
// YYYY-MM-DD` (Keep a Changelog), which the release workflow runs before it
// builds anything. The release commit moves the [Unreleased] entries there.
//
// Run from anywhere: node desktop/scripts/check-versions.mjs [--tag v0.1.0]
// It prints each problem and exits 1, or prints the version and exits 0.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

// The Cargo packages of the workspace, relative to desktop/.
export const MEMBERS = ["src-tauri", "crates/ion-llm-core", "crates/ion-llm-daemon"];

// The Tauri configuration files, relative to desktop/. Tauri merges the
// file for the build's OS over tauri.conf.json, so a version in any of them
// would replace the one Tauri reads from Cargo.toml.
export const TAURI_CONFIGS = [
  "src-tauri/tauri.conf.json",
  "src-tauri/tauri.windows.conf.json",
  "src-tauri/tauri.macos.conf.json",
  "src-tauri/tauri.linux.conf.json",
];

// The repository's changelog, relative to desktop/.
export const CHANGELOG = "../CHANGELOG.md";

const SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?$/;

/** The lines of the TOML table `name` (`[name]`), without its header. */
function table(text, name) {
  const lines = text.split(/\r?\n/);
  const start = lines.findIndex((line) => line.trim() === `[${name}]`);
  if (start < 0) return null;
  const body = [];
  for (const line of lines.slice(start + 1)) {
    if (/^\s*\[/.test(line)) break;
    body.push(line);
  }
  return body;
}

/** The value of `key = "value"` in a table's lines, or null. */
function stringKey(lines, key) {
  for (const line of lines) {
    const match = line.match(new RegExp(`^\\s*${key.replace(".", "\\.")}\\s*=\\s*"([^"]*)"\\s*(#.*)?$`));
    if (match) return match[1];
  }
  return null;
}

function inherits(lines) {
  return lines.some((line) => /^\s*version\.workspace\s*=\s*true\s*(#.*)?$/.test(line));
}

/**
 * Problems with the version fields, as sentences; empty when they agree.
 * `files` maps a path relative to desktop/ to its text. `tag` is optional.
 */
export function versionProblems(files, tag) {
  const problems = [];
  const workspace = table(files["Cargo.toml"] ?? "", "workspace.package");
  const version = workspace && stringKey(workspace, "version");
  if (!version) {
    problems.push("desktop/Cargo.toml has no [workspace.package] version.");
  } else if (!SEMVER.test(version)) {
    problems.push(`desktop/Cargo.toml's version ${version} is not a SemVer version.`);
  }
  for (const member of MEMBERS) {
    const path = `${member}/Cargo.toml`;
    const pkg = table(files[path] ?? "", "package");
    if (!pkg) {
      problems.push(`desktop/${path} has no [package] table.`);
    } else if (!inherits(pkg)) {
      const own = stringKey(pkg, "version");
      problems.push(
        `desktop/${path} sets ${own ? `version ${own}` : "no version"}; use version.workspace = true.`,
      );
    }
  }
  for (const path of TAURI_CONFIGS) {
    const tauri = JSON.parse(files[path] ?? "{}");
    if (Object.hasOwn(tauri, "version")) {
      problems.push(`desktop/${path} sets version ${tauri.version}; remove it so Tauri reads Cargo.toml.`);
    }
  }
  const pkgJson = JSON.parse(files["package.json"] ?? "{}");
  if (version && pkgJson.version !== version) {
    problems.push(`desktop/package.json has version ${pkgJson.version}, not ${version}.`);
  }
  const lock = JSON.parse(files["package-lock.json"] ?? "{}");
  const lockRoot = lock.packages?.[""]?.version;
  if (version && (lock.version !== version || lockRoot !== version)) {
    problems.push(
      `desktop/package-lock.json has version ${lock.version} (root package ${lockRoot}), not ${version}; run npm install --package-lock-only.`,
    );
  }
  if (tag !== undefined && version && tag !== `v${version}`) {
    problems.push(`The tag ${tag} does not name the Cargo version ${version}; tag v${version}.`);
  }
  if (tag !== undefined && version && !changelogSection(files[CHANGELOG] ?? "", version)) {
    problems.push(
      `CHANGELOG.md has no "## [${version}] - YYYY-MM-DD" section; move the [Unreleased] entries under it before tagging.`,
    );
  }
  return problems;
}

/** Whether `text` has the dated Keep a Changelog heading for `version`. */
function changelogSection(text, version) {
  const heading = `## [${version}] - `;
  return text
    .split(/\r?\n/)
    .some((line) => line.startsWith(heading) && /^\d{4}-\d{2}-\d{2}$/.test(line.slice(heading.length).trimEnd()));
}

/** The files versionProblems reads, from the desktop/ folder `desktop`. */
export function readVersionFiles(desktop) {
  const names = [
    "Cargo.toml",
    ...MEMBERS.map((member) => `${member}/Cargo.toml`),
    ...TAURI_CONFIGS,
    "package.json",
    "package-lock.json",
    CHANGELOG,
  ];
  return Object.fromEntries(names.map((name) => [name, readFileSync(join(desktop, name), "utf8")]));
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const args = process.argv.slice(2);
  let tag;
  if (args.length === 2 && args[0] === "--tag") {
    tag = args[1];
  } else if (args.length !== 0) {
    console.error("usage: node desktop/scripts/check-versions.mjs [--tag vX.Y.Z]");
    process.exit(2);
  }
  const desktop = fileURLToPath(new URL("..", import.meta.url));
  const files = readVersionFiles(desktop);
  const problems = versionProblems(files, tag);
  if (problems.length > 0) {
    for (const problem of problems) console.error(problem);
    process.exit(1);
  }
  const version = stringKey(table(files["Cargo.toml"], "workspace.package"), "version");
  console.log(`Herd version ${version}${tag ? `, matching tag ${tag}` : ""}.`);
}

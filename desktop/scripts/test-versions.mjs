// Tests scripts/check-versions.mjs (SDD-02 FR-16): the repository's own
// version fields agree, and each kind of drift, a tag that names another
// version and a tag without its dated CHANGELOG.md section, is reported.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { CHANGELOG, MEMBERS, readVersionFiles, TAURI_CONFIGS, versionProblems } from "./check-versions.mjs";

const desktop = fileURLToPath(new URL("..", import.meta.url));
const script = fileURLToPath(new URL("check-versions.mjs", import.meta.url));

function fixture(version = "1.2.3") {
  const member = (name) => `[package]\nname = "${name}"\nversion.workspace = true\nedition = "2021"\n\n[dependencies]\nserde = "1"\n`;
  return {
    "Cargo.toml": `[workspace]\nmembers = []\n\n[workspace.package]\nversion = "${version}"\n\n[profile.release]\nlto = true\n`,
    ...Object.fromEntries(MEMBERS.map((m) => [`${m}/Cargo.toml`, member(m)])),
    ...Object.fromEntries(TAURI_CONFIGS.map((path) => [path, JSON.stringify({ bundle: { targets: ["app"] } })])),
    "src-tauri/tauri.conf.json": JSON.stringify({ productName: "Herd", identifier: "x.y" }),
    "package.json": JSON.stringify({ name: "ion-llm", version }),
    "package-lock.json": JSON.stringify({ name: "ion-llm", version, packages: { "": { name: "ion-llm", version } } }),
    [CHANGELOG]: `# Changelog\n\n## [Unreleased]\n\n## [${version}] - 2026-12-14\n\n### Added\n\n- Herd.\n`,
  };
}

// The repository passes, and the CLI says so.
assert.deepEqual(versionProblems(readVersionFiles(desktop)), []);
const ok = spawnSync(process.execPath, [script], { encoding: "utf8" });
assert.equal(ok.status, 0, ok.stderr);
assert.match(ok.stdout, /^Herd version \d+\.\d+\.\d+/);

// An agreeing fixture passes, with and without the matching tag.
assert.deepEqual(versionProblems(fixture()), []);
assert.deepEqual(versionProblems(fixture(), "v1.2.3"), []);
assert.deepEqual(versionProblems(fixture("0.1.0-rc.1"), "v0.1.0-rc.1"), []);

// Each drift is named.
const one = (files, tag) => {
  const problems = versionProblems(files, tag);
  assert.equal(problems.length, 1, problems.join("\n"));
  return problems[0];
};
{
  const files = fixture();
  files["package.json"] = JSON.stringify({ name: "ion-llm", version: "1.2.4" });
  assert.match(one(files), /package\.json has version 1\.2\.4, not 1\.2\.3/);
}
{
  const files = fixture();
  files["package-lock.json"] = JSON.stringify({ version: "1.2.3", packages: { "": { version: "1.0.0" } } });
  assert.match(one(files), /package-lock\.json .*root package 1\.0\.0/);
}
{
  const files = fixture();
  files["crates/ion-llm-core/Cargo.toml"] = `[package]\nname = "ion-llm-core"\nversion = "1.2.3"\n`;
  assert.match(one(files), /crates\/ion-llm-core\/Cargo\.toml sets version 1\.2\.3; use version\.workspace = true/);
}
{
  const files = fixture();
  // A version key in another table is not the package's.
  files["src-tauri/Cargo.toml"] = `[package]\nname = "ion-llm"\n\n[dependencies]\nversion.workspace = true\n`;
  assert.match(one(files), /src-tauri\/Cargo\.toml sets no version/);
}
{
  const files = fixture();
  files["src-tauri/tauri.conf.json"] = JSON.stringify({ version: "1.2.3" });
  assert.match(one(files), /tauri\.conf\.json sets version 1\.2\.3; remove it/);
}
for (const path of TAURI_CONFIGS.slice(1)) {
  // A per-OS file merged over tauri.conf.json may not set a version either.
  const files = fixture();
  files[path] = JSON.stringify({ version: "1.2.4", bundle: { targets: ["app"] } });
  assert.equal(one(files), `desktop/${path} sets version 1.2.4; remove it so Tauri reads Cargo.toml.`);
}
{
  const files = fixture();
  files["Cargo.toml"] = `[workspace]\nmembers = []\n`;
  const problems = versionProblems(files);
  assert.match(problems[0], /no \[workspace\.package\] version/);
}
assert.match(one(fixture("1.2")), /not a SemVer version/);
assert.match(one(fixture(), "v1.2.4"), /tag v1\.2\.4 does not name the Cargo version 1\.2\.3/);
assert.match(one(fixture(), "1.2.3"), /tag 1\.2\.3 does not name/);

// A tag needs the version's dated changelog section; without a tag it is not
// checked, so main's CI passes while the entries are still under [Unreleased].
for (const changelog of [
  "# Changelog\n\n## [Unreleased]\n\n- Herd.\n",
  "# Changelog\n\n## [1.2.3]\n\n- Herd.\n",
  "# Changelog\n\n## [1.2.3] - Unreleased\n\n- Herd.\n",
  "# Changelog\n\n## [1.2.30] - 2026-12-14\n\n- Herd.\n",
  "# Changelog\n\n### [1.2.3] - 2026-12-14\n\n- Herd.\n",
]) {
  const files = { ...fixture(), [CHANGELOG]: changelog };
  assert.equal(
    one(files, "v1.2.3"),
    'CHANGELOG.md has no "## [1.2.3] - YYYY-MM-DD" section; move the [Unreleased] entries under it before tagging.',
  );
  assert.deepEqual(versionProblems(files), []);
}
assert.deepEqual(
  versionProblems({ ...fixture(), [CHANGELOG]: "# Changelog\r\n\r\n## [1.2.3] - 2026-12-14\r\n" }, "v1.2.3"),
  [],
);

// The CLI fails on a tag that names another version, and on bad arguments.
const wrongTag = spawnSync(process.execPath, [script, "--tag", "v999.0.0"], { encoding: "utf8" });
assert.equal(wrongTag.status, 1);
assert.match(wrongTag.stderr, /tag v999\.0\.0 does not name/);
assert.equal(spawnSync(process.execPath, [script, "--tag"], { encoding: "utf8" }).status, 2);

console.log("check-versions: ok");

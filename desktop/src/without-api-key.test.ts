// The webview's copy of the rule that keeps the engine API key out of the last started
// configuration (`without_api_key` in ion-llm-core's presets.rs): the same cases as its Rust test,
// under the POSIX split (Linux, macOS) and the Windows one.
import { describe, expect, it } from "vitest";
import { withoutApiKey, withPresetKey } from "./lib/unsaved";

const kept = `--chat-template-kwargs '{"enable_thinking":false}' --api-key-file "/k/engine key"`;

const recorded: [string, string | null][] = [
  ["--alias x --api-key sk-one --ctx-shift", "--alias x --ctx-shift"],
  [`--api-key=sk-two ${kept}`, kept],
  [`${kept} --api-key "sk three" -c 4`, `${kept} -c 4`],
  ["-c 4 --api-key", "-c 4"],
  ["--api-key sk-four", null],
  ["--api-key=sk-five --api-key sk-six", null],
  // Every other spelling llama.cpp reads: the underscore, `=` and a glued value.
  ["--alias x --api_key sk-seven -c 4", "--alias x -c 4"],
  ["--api_key=sk-eight -c 4", "-c 4"],
  ["-c 4 --api-keysk-nine", "-c 4"],
  ["--api_keysk-ten -c 4", "-c 4"],
  ["--api-keysk=eleven", null],
  // The key file options hold a path, not a key, in every spelling.
  ["--api_key_file /k --api_key sk-twelve", "--api_key_file /k"],
  ["--api-key-file=/k --api-key=sk-thirteen", "--api-key-file=/k"],
  ["--api_key_file=/k --api-keysk-fourteen", "--api_key_file=/k"],
];

const unchanged: (string | null)[] = [
  null,
  "",
  `  --alias  'a b'   ${kept} `,
  "--api_key_file /k  --api-key-file=/j",
];

for (const [os, posix] of [["POSIX", true], ["Windows", false]] as const) {
  describe(`withoutApiKey, split as on ${os}`, () => {
    it("drops the key in every spelling and keeps every other argument as typed", () => {
      for (const [extra, expected] of recorded) expect(withoutApiKey(extra, posix), extra).toBe(expected);
    });

    it("returns a configuration without a key unchanged", () => {
      for (const extra of unchanged) expect(withoutApiKey(extra, posix), String(extra)).toBe(extra);
    });

    it("gives nothing for text the launch parser refuses, which might hide a key", () => {
      // An unclosed quote, bare JSON and a flag ion manages.
      expect(withoutApiKey(`--api-key "sk -c 4`, posix)).toBeNull();
      expect(withoutApiKey(`--api-key sk {"a":1}`, posix)).toBeNull();
      expect(withoutApiKey("--port=9 --api-key sk", posix)).toBeNull();
      expect(withoutApiKey("--port 9", posix)).toBeNull();
    });
  });
}

it("reads a backslash as each platform's split does", () => {
  // POSIX: the escaped space joins one word, so the key's value is `sk\ one` and all of it goes.
  expect(withoutApiKey(String.raw`--api-key sk\ one -c 4`, true)).toBe("-c 4");
  // Windows keeps the backslash as typed: `one` is a word of its own.
  expect(withoutApiKey(String.raw`--api-key sk\ one -c 4`, false)).toBe("one -c 4");
});

it("gives a Last used card its preset's own Extra arguments when the record only lost the key", () => {
  for (const own of ["--api-key s3cret -fa on", "--api-key=s3cret -fa on", "-fa on --api_key s3cret", "-fa on --api-keys3cret"]) {
    expect(withPresetKey(own, "-fa on", false), own).toBe(own);
  }
  // A key alone: the record holds nothing.
  expect(withPresetKey("--api-key s3cret", null, true)).toBe("--api-key s3cret");
  expect(withPresetKey("--api-key s3cret", "", true)).toBe("--api-key s3cret");
});

it("puts the preset's key in front of a record that differs otherwise", () => {
  expect(withPresetKey("-fa on --api-key s3cret", "-fa off", true)).toBe("--api-key s3cret -fa off");
  expect(withPresetKey("--api-key=a -c 4 --api_key b", "-c 8", true)).toBe("--api-key=a --api_key b -c 8");
  expect(withPresetKey("--api-key s3cret -fa on", null, true)).toBe("--api-key s3cret");
  // A trailing option without a value carries no key, so nothing is put back.
  expect(withPresetKey("-fa on --api-key", "-fa off", true)).toBe("-fa off");
});

it("keeps the record when the preset holds no key or text the launch refuses", () => {
  expect(withPresetKey("-fa on", "-fa off", true)).toBe("-fa off");
  expect(withPresetKey(null, "-fa off", true)).toBe("-fa off");
  expect(withPresetKey(undefined, null, true)).toBeNull();
  expect(withPresetKey(`--api-key "s3cret -fa on`, "-fa on", true)).toBe("-fa on");
  expect(withPresetKey("-fa on", "-fa on", true)).toBe("-fa on");
});

it("reads a record written before keys were dropped as the same launch, without doubling the key", () => {
  expect(withPresetKey("--api-key k -c 2", "--api-key k -c 2", true)).toBe("--api-key k -c 2");
  expect(withPresetKey("--api-key k -c 2", "--api-key=old -c 2", false)).toBe("--api-key k -c 2");
  expect(withPresetKey("--api-key k -c 2", "--api-key k -c 4", true)).toBe("--api-key k -c 4");
  // A preset without a key leaves any record as it is.
  expect(withPresetKey("-c 2", "--api-key k -c 2", true)).toBe("--api-key k -c 2");
});

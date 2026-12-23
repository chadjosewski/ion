import { expect, it } from "vitest";
import { conflictFact, conflictKind } from "./conflictKind";

const envelope = (details?: unknown) => ({ error: { code: "conflict", message: "m", retryable: true, details } });

it("reads the typed kind and its facts from an error envelope's details", () => {
  expect(conflictKind(envelope({ kind: "paths_busy" }))).toBe("paths_busy");
  expect(conflictKind(envelope({ kind: "review_changed", changed: ["usage"] }))).toBe("review_changed");
  expect(conflictKind(envelope({ kind: "settings_conflict" }))).toBe("settings_conflict");
  expect(conflictFact(envelope({ kind: "review_changed", changed: ["usage"] }), "changed")).toEqual(["usage"]);
});

it("finds no kind in a plain conflict, an unknown kind or anything that is no envelope", () => {
  expect(conflictKind(envelope())).toBeNull();
  expect(conflictKind(envelope({ path: "/m/a.gguf" }))).toBeNull();
  expect(conflictKind(envelope({ kind: "something_else" }))).toBeNull();
  expect(conflictKind(envelope(["paths_busy"]))).toBeNull();
  expect(conflictKind(new Error("paths_busy"))).toBeNull();
  expect(conflictKind("paths_busy")).toBeNull();
  expect(conflictKind(null)).toBeNull();
  expect(conflictFact(envelope({ changed: ["usage"] }), "changed")).toBeUndefined();
});

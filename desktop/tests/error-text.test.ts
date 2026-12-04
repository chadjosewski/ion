import { expect, it } from "vitest";
import * as errors from "../src/lib/errorText";

const fallback = "Herd could not complete this action. Try again.";
const envelope = {
  error: { code: "conflict", message: "Choose another port, then try again.", retryable: true },
};

it("shows the structured message through the shared formatter and existing consumers", () => {
  expect(errors.formatError(envelope, fallback)).toBe(envelope.error.message);
  expect(errors.errorText(envelope, fallback)).toBe(envelope.error.message);
  expect(errors.herdErrorDetail(envelope, fallback)).toBe(envelope.error.message);
});

it("keeps legacy strings, native errors and prefix-free detail behavior", () => {
  expect(errors.formatError("Legacy message", fallback)).toBe("Legacy message");
  expect(errors.formatError(new Error("Native message"), fallback)).toBe("Native message");
  expect(errors.herdErrorDetail("server request failed: Try again.", fallback)).toBe("Try again.");
});

it("uses the caller's fallback for empty and malformed values without coercion", () => {
  for (const value of [null, undefined, "", "   ", new Error(), new Error(" \t\n"), {}, [], 7, { error: null },
    { error: { message: "Incomplete" } }, { error: { ...envelope.error, message: "" } },
    { error: { ...envelope.error, retryable: "yes" } },
    { error: { ...envelope.error, code: "" } }, { error: { ...envelope.error, message: "  " } },
    { error: { ...envelope.error, message: { toString: () => { throw new Error("Do not coerce"); } } } }]) {
    expect(errors.formatError(value, fallback)).toBe(fallback);
  }
});

it("renders future codes and extra fields without displaying diagnostic details", () => {
  const value = { error: { ...envelope.error, code: "future.failure", details: { private: "not for display" } }, extra: 1 };
  expect(errors.formatError(value, fallback)).toBe(envelope.error.message);
});

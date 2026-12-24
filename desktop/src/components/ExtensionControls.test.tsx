// @vitest-environment jsdom
// The Number control tells text the browser cannot read as a number from a blank: the input reports
// "" for both, and only `validity.badInput` says which it was.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ControlGroup, ExtensionValues } from "../api/tauri";
import { ExtensionControlsView } from "./ExtensionControls";

const groups: ControlGroup[] = [{ extension_id: "example.policy", problem: null, controls: [
  { key: "ratio", label: "Ratio", help: "", kind: { type: "number", min: 0.5, max: 2.5 }, default: 1.5, restart: "next_request", provenance: null },
] }];
const values: ExtensionValues = { "example.policy": { ratio: 2 } };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
});

const ratio = () => document.getElementById("ext-example.policy-ratio") as HTMLInputElement;
const message = () => document.getElementById("ext-example.policy-ratio-message")?.textContent ?? null;
/** What the browser does as the user types: the input's value is `value`, and `badInput` whether it could not read the text. */
async function input(value: string, badInput: boolean) {
  await act(async () => {
    Object.defineProperty(ratio(), "validity", { configurable: true, value: { badInput } });
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(ratio(), value);
    ratio().dispatchEvent(new Event("input", { bubbles: true }));
  });
}

it("reads the input's own validity, so a test can stand in for the browser", () => {
  const element = document.createElement("input");
  element.type = "number";
  expect(element.validity.badInput).toBe(false);
  Object.defineProperty(element, "validity", { configurable: true, value: { badInput: true } });
  expect(element.validity.badInput).toBe(true);
});

it("says Numbers only for text the browser cannot read, and keeps the value", async () => {
  const onChange = vi.fn();
  await act(async () => root.render(<ExtensionControlsView groups={groups} values={values} onChange={onChange} onValidity={() => {}} />));
  expect(ratio().value).toBe("2");
  await input("", true);
  expect(message()).toBe("Numbers only");
  expect(ratio().getAttribute("aria-invalid")).toBe("true");
  expect(onChange).not.toHaveBeenCalled();
});

it("clears the value when the field is left blank", async () => {
  const onChange = vi.fn();
  await act(async () => root.render(<ExtensionControlsView groups={groups} values={values} onChange={onChange} onValidity={() => {}} />));
  await input("", false);
  expect(message()).toBeNull();
  expect(ratio().getAttribute("aria-invalid")).toBe("false");
  expect(onChange).toHaveBeenCalledTimes(1);
  expect(onChange).toHaveBeenCalledWith({ "example.policy": {} });
});

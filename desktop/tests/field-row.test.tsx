// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act, type ReactElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it } from "vitest";
import { FieldRow } from "../src/components/FieldRow";
import { IntField } from "../src/components/IntField";

let container: HTMLDivElement;
let root: Root;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});
afterEach(() => {
  act(() => root.unmount());
  container.remove();
});

const BOUNDS = { min: 1, max: 10 };
const noop = () => {};

/** index.css's rule that hides the notes, read from the file so the test checks the shipped selector. */
function metaHiddenSelector(): string {
  const css = readFileSync(resolve(process.cwd(), "src/index.css"), "utf8");
  const rule = css.match(/([^{}]*>\s*\[data-field-meta\])\s*\{\s*display:\s*none;/);
  if (!rule) throw new Error("index.css has no rule hiding [data-field-meta]");
  return rule[1].replace(/\/\*[\s\S]*?\*\//g, "").trim();
}

function row(): HTMLElement {
  return container.querySelector("[data-field-row]") as HTMLElement;
}

async function render(node: ReactElement) {
  await act(async () => root.render(node));
}

it("copies the notes' and the messages' whole text into their tooltips", async () => {
  await render(
    <FieldRow label="Context size" htmlFor="f" help="Help text."
      meta={<><span>Engine default: 4096</span><span>Override source: preset “Personal”</span></>}>
      <IntField id="f" name="f" bounds={BOUNDS} value={3} onChange={noop} onValidity={noop} mark="A note from the check." tone="note" />
    </FieldRow>);
  const meta = row().querySelector("[data-field-meta]") as HTMLElement;
  expect(meta.title).toBe("Engine default: 4096 · Override source: preset “Personal”");
  const message = row().querySelector("[data-field-control]")!.children[1] as HTMLElement;
  expect(message.title).toBe("A note from the check.");
  expect((row().querySelector("label") as HTMLElement).title).toBe("Context size");
});

it("names the notes and the messages in the control's description, keeping the control's own", async () => {
  await render(
    <FieldRow label="Threads" htmlFor="t" help="Help text." descriptionId="t-help" meta={<span>Override source: this launch</span>}>
      <IntField id="t" name="t" describedBy="t-help" bounds={BOUNDS} value={3} onChange={noop} onValidity={noop} mark="Checked note." tone="note" />
    </FieldRow>);
  const input = container.querySelector("#t") as HTMLInputElement;
  const ids = input.getAttribute("aria-describedby")!.split(" ");
  expect(ids[0]).toBe("t-help");
  const text = ids.map(id => document.getElementById(id)?.textContent);
  expect(text).toContain("Override source: this launch");
  expect(text).toContain("Checked note.");
  // Without a mark the message's id goes, and the notes' stays.
  await render(
    <FieldRow label="Threads" htmlFor="t" help="Help text." descriptionId="t-help" meta={<span>Override source: this launch</span>}>
      <IntField id="t" name="t" describedBy="t-help" bounds={BOUNDS} value={3} onChange={noop} onValidity={noop} />
    </FieldRow>);
  const after = input.getAttribute("aria-describedby")!.split(" ");
  expect(after).toHaveLength(2);
  expect(after.map(id => document.getElementById(id)?.textContent)).toEqual(["Help text.", "Override source: this launch"]);
});

it("renders the reset slot after the notes", async () => {
  await render(
    <FieldRow label="Top P" htmlFor="p" help="Help." meta={<span>Engine default: 0.9</span>}
      reset={<button type="button" aria-label="Reset Top P override">Reset</button>}>
      <input id="p" />
    </FieldRow>);
  const children = [...row().children];
  const meta = children.findIndex(child => child.hasAttribute("data-field-meta"));
  const reset = children.findIndex(child => child.querySelector('button[aria-label="Reset Top P override"]'));
  expect(meta).toBeGreaterThan(-1);
  expect(reset).toBe(meta + 1);
});

it("lets only an error or a warning take the notes' place", async () => {
  const selector = metaHiddenSelector();
  expect(selector).toContain("[data-field-alert]");
  const metaHidden = () => row().matches(selector.replace(/\s*>\s*\[data-field-meta\]$/, ""));
  // A neutral mark (a check's note) shares the line: the override source stays.
  await render(
    <FieldRow label="GPU layers" htmlFor="g" help="Help." meta={<span>Override source: preset “Personal”</span>}>
      <IntField id="g" name="g" bounds={BOUNDS} value={3} onChange={noop} onValidity={noop} mark="Uses 40 layers." tone="note" />
    </FieldRow>);
  expect(row().querySelector("[data-field-alert]")).toBeNull();
  expect(metaHidden()).toBe(false);
  // An error mark replaces the notes.
  await render(
    <FieldRow label="GPU layers" htmlFor="g" help="Help." meta={<span>Override source: preset “Personal”</span>}>
      <IntField id="g" name="g" bounds={BOUNDS} value={3} onChange={noop} onValidity={noop} mark="Too many layers." tone="error" />
    </FieldRow>);
  expect(row().querySelector("[data-field-alert]")!.textContent).toBe("Too many layers.");
  expect(metaHidden()).toBe(true);
  // So does the field's own error.
  await render(
    <FieldRow label="GPU layers" htmlFor="g" help="Help." meta={<span>Override source: preset “Personal”</span>}>
      <IntField id="g" name="g" bounds={BOUNDS} value={30} onChange={noop} onValidity={noop} />
    </FieldRow>);
  expect(row().querySelector("[data-field-alert]")!.textContent).toBe("At most 10");
  expect(metaHidden()).toBe(true);
  // Without a message the notes show.
  await render(
    <FieldRow label="GPU layers" htmlFor="g" help="Help." meta={<span>Override source: preset “Personal”</span>}>
      <IntField id="g" name="g" bounds={BOUNDS} value={3} onChange={noop} onValidity={noop} />
    </FieldRow>);
  expect(metaHidden()).toBe(false);
});

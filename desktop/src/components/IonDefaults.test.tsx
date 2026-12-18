// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it } from "vitest";
import { IonDefaultControlView, IonDefaultsNoticeView } from "./IonDefaults";

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const noop = () => {};
const error = "ion could not keep this value. ".repeat(8).trim();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
});

const held = () => Array.from(container.querySelectorAll<HTMLElement>("[data-full-text]"));

it("keeps a field's ion default control on one line, its error and question held there", async () => {
  await act(async () => {
    root.render(<IonDefaultControlView state={{ kind: "ion_default", value: 8192 }} confirming={false} busy={false} error={error}
      onKeep={noop} onAsk={noop} onConfirm={noop} onCancel={noop} />);
  });
  const row = container.firstElementChild as HTMLElement;
  expect(row.className).not.toContain("flex-wrap");
  expect(held().map((text) => text.title)).toEqual([error]);

  await act(async () => {
    root.render(<IonDefaultControlView state={{ kind: "user", shipped: 8192 }} confirming busy={false} error={null}
      onKeep={noop} onAsk={noop} onConfirm={noop} onCancel={noop} />);
  });
  expect(held().map((text) => text.title)).toEqual(["Replace this value with 8,192?"]);
});

it("shows the notice's Dismiss error on its title line, so the notice keeps its height", async () => {
  await act(async () => { root.render(<IonDefaultsNoticeView busy={false} error={error} onDismiss={noop} />); });
  const title = Array.from(container.querySelectorAll("div")).find((div) => div.firstChild?.textContent === "ion now marks its own defaults")!;
  expect(title).toBeTruthy();
  const titleError = Array.from(title.querySelectorAll<HTMLElement>("[data-full-text]")).find((text) => text.title === error);
  expect(titleError?.className).toContain("truncate");
});

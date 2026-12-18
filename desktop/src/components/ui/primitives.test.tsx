// @vitest-environment jsdom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { clampSplit, loadSplit, saveSplit } from "../../lib/layout";
import { ActionMenu, type MenuItem } from "./ActionMenu";
import { HelpTip } from "./HelpTip";
import { Splitter } from "./Splitter";
import { Tabs } from "./Tabs";

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  localStorage.clear();
  container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
});

it("clampSplit keeps both minimums", () => {
  expect(clampSplit(1500, 1200, 560, 300)).toBe(900);
  expect(clampSplit(100, 1200, 560, 300)).toBe(560);
  expect(clampSplit(700, 800, 560, 300)).toBe(560);
});

it("loadSplit ignores garbage and saveSplit round-trips", () => {
  localStorage.setItem("ion.layout.v1.home", "NaN");
  expect(loadSplit("home", 640)).toBe(640);
  saveSplit("home", 700);
  expect(localStorage.getItem("ion.layout.v1.home")).toBe("700");
  expect(loadSplit("home", 640)).toBe(700);
});

it("Splitter double-click resets and persists", async () => {
  saveSplit("home", 900);
  await act(async () => root.render(
    <Splitter id="home" direction="row" defaultSize={640} minA={200} minB={200}>
      {[<div key="a">A</div>, <div key="b">B</div>]}
    </Splitter>));
  const divider = container.querySelector('[role="separator"]') as HTMLElement;
  expect(divider).not.toBeNull();
  await act(async () => { divider.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  expect(localStorage.getItem("ion.layout.v1.home")).toBe("640");
});

it("Splitter keyboard arrows move the divider by 16 px and persist", async () => {
  saveSplit("k", 400);
  await act(async () => root.render(
    <Splitter id="k" direction="row" defaultSize={400} minA={100} minB={100}>
      {[<div key="a">A</div>, <div key="b">B</div>]}
    </Splitter>));
  const divider = container.querySelector('[role="separator"]') as HTMLElement;
  await act(async () => { divider.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true })); });
  expect(localStorage.getItem("ion.layout.v1.k")).toBe("416");
});

// Each case mounts a fresh Splitter (beforeEach), so a size comes from its own defaultSize and minimums.
it("Splitter keeps pane B's minimum beside the divider", async () => {
  const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({ width: 1000, height: 1000 } as DOMRect);
  try {
    await act(async () => root.render(
      <Splitter id="m" direction="row" defaultSize={900} minA={560} minB={300}>
        {[<div key="a">A</div>, <div key="b">B</div>]}
      </Splitter>));
    const [a] = Array.from(container.querySelector('[role="separator"]')!.parentElement!.children) as HTMLElement[];
    // 1000 less the 4 px divider leaves 996: pane B keeps its 300, so pane A gets 696, not 900.
    expect(a.style.flex).toBe("0 0 696px");
  } finally {
    rect.mockRestore();
  }
});

it("Splitter sized by pane B keeps pane A's minimum beside the divider", async () => {
  const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({ width: 1000, height: 1000 } as DOMRect);
  try {
    await act(async () => root.render(
      <Splitter id="c" direction="column" fixed="b" defaultSize={400} minA={692} minB={32}>
        {[<div key="a">A</div>, <div key="b">B</div>]}
      </Splitter>));
    const [, , b] = Array.from(container.querySelector('[role="separator"]')!.parentElement!.children) as HTMLElement[];
    // Pane A keeps its 692 beside the divider: pane B gets 1000 - 4 - 692 = 304, not its 400.
    expect(b.style.flex).toBe("0 0 304px");
  } finally {
    rect.mockRestore();
  }
});

it("Splitter sized by pane B keeps its default size when both minimums allow it", async () => {
  const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({ width: 1000, height: 1000 } as DOMRect);
  try {
    await act(async () => root.render(
      <Splitter id="d" direction="column" fixed="b" defaultSize={260} minA={692} minB={32}>
        {[<div key="a">A</div>, <div key="b">B</div>]}
      </Splitter>));
    const [, , b] = Array.from(container.querySelector('[role="separator"]')!.parentElement!.children) as HTMLElement[];
    expect(b.style.flex).toBe("0 0 260px");
  } finally {
    rect.mockRestore();
  }
});

it("Splitter sized by pane B stores B's size and the divider moves the other way", async () => {
  await act(async () => root.render(
    <Splitter id="b" direction="column" fixed="b" defaultSize={260} minA={100} minB={32}>
      {[<div key="a">A</div>, <div key="b">B</div>]}
    </Splitter>));
  const divider = container.querySelector('[role="separator"]') as HTMLElement;
  const [a, , b] = Array.from(divider.parentElement!.children) as HTMLElement[];
  expect(b.style.flex).toBe("0 0 260px");
  expect(a.style.flex).toContain("1 1");
  await act(async () => { divider.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true })); });
  expect(localStorage.getItem("ion.layout.v1.b")).toBe("244");
  await act(async () => { divider.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true })); });
  expect(localStorage.getItem("ion.layout.v1.b")).toBe("260");
  await act(async () => { divider.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  expect(localStorage.getItem("ion.layout.v1.b")).toBe("260");
});

it("Tabs switch with ArrowRight", async () => {
  const onChange = vi.fn();
  const tabs = [{ id: "a", label: "A" }, { id: "b", label: "B" }, { id: "c", label: "C" }];
  await act(async () => root.render(<Tabs tabs={tabs} active="a" onChange={onChange}>panel</Tabs>));
  expect(container.querySelector('[role="tablist"]')).not.toBeNull();
  expect(container.querySelector('[role="tabpanel"]')?.textContent).toBe("panel");
  const active = container.querySelector('[role="tab"][aria-selected="true"]') as HTMLElement;
  await act(async () => { active.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true })); });
  expect(onChange).toHaveBeenCalledWith("b");
});

it("HelpTip shows on focus and hides on Escape", async () => {
  await act(async () => root.render(<HelpTip label="Context">Tokens kept in memory</HelpTip>));
  const button = container.querySelector('button[aria-label="Help: Context"]') as HTMLButtonElement;
  expect(button).not.toBeNull();
  expect(container.textContent).not.toContain("Tokens kept in memory");
  await act(async () => { button.focus(); });
  expect(container.textContent).toContain("Tokens kept in memory");
  await act(async () => { button.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
  expect(container.textContent).not.toContain("Tokens kept in memory");
});

it("ActionMenu shows a disabled item's reason and does not run it", async () => {
  const blocked = vi.fn();
  const allowed = vi.fn();
  const items: MenuItem[] = [
    { id: "go", label: "Go", onSelect: allowed },
    { id: "del", label: "Delete", disabledReason: "In use by the server", onSelect: blocked },
  ];
  function Host() {
    const [n] = useState(0);
    return <ActionMenu items={items} label={`Actions ${n}`} />;
  }
  await act(async () => root.render(<Host />));
  const trigger = container.querySelector('button[aria-label="Actions 0"]') as HTMLButtonElement;
  await act(async () => { trigger.click(); });
  expect(container.textContent).toContain("In use by the server");
  const del = Array.from(container.querySelectorAll('[role="menuitem"]')).find((e) => e.textContent?.includes("Delete")) as HTMLElement;
  await act(async () => { del.click(); });
  expect(blocked).not.toHaveBeenCalled();
  const go = Array.from(container.querySelectorAll('[role="menuitem"]')).find((e) => e.textContent?.includes("Go")) as HTMLElement;
  await act(async () => { go.click(); });
  expect(allowed).toHaveBeenCalledTimes(1);
});

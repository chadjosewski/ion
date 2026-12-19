// @vitest-environment jsdom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { clampSplit, loadSplit, saveSplit } from "../../lib/layout";
import { ActionMenu, menuPlace, type MenuItem } from "./ActionMenu";
import { FullText } from "./FullText";
import { HelpTip } from "./HelpTip";
import { Paged } from "./Paged";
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

it("Splitter sized by pane B gives it no negative size when the space is under both minimums", async () => {
  const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({ width: 1000, height: 773 } as DOMRect);
  try {
    await act(async () => root.render(
      <Splitter id="e" direction="column" fixed="b" defaultSize={260} minA={793} minB={32}>
        {[<div key="a">A</div>, <div key="b">B</div>]}
      </Splitter>));
    const divider = container.querySelector('[role="separator"]')!;
    const [, , b] = Array.from(divider.parentElement!.children) as HTMLElement[];
    // 773 - 4 = 769 cannot hold 793 + 32: pane B keeps its 32 px, pane A takes the 737 left.
    expect(b.style.flex).toBe("0 0 32px");
    expect(divider.getAttribute("aria-valuenow")).toBe("32");
    // The value is pane B's, so its bounds are pane B's: no lower than minB.
    expect(divider.getAttribute("aria-valuemin")).toBe("32");
  } finally {
    rect.mockRestore();
  }
  const tiny = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({ width: 1000, height: 20 } as DOMRect);
  try {
    await act(async () => root.render(
      <Splitter key="f" id="f" direction="column" fixed="b" defaultSize={260} minA={793} minB={32}>
        {[<div key="a">A</div>, <div key="b">B</div>]}
      </Splitter>));
    const [, , b] = Array.from(container.querySelector('[role="separator"]')!.parentElement!.children) as HTMLElement[];
    expect(b.style.flex).toBe("0 0 16px");
  } finally {
    tiny.mockRestore();
  }
});

it("Splitter sized by pane A names its value's bounds as pane A's", async () => {
  const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({ width: 1204, height: 500 } as DOMRect);
  try {
    await act(async () => root.render(
      <Splitter id="g" direction="row" defaultSize={700} minA={560} minB={300}>
        {[<div key="a">A</div>, <div key="b">B</div>]}
      </Splitter>));
    const divider = container.querySelector('[role="separator"]')!;
    expect([divider.getAttribute("aria-valuemin"), divider.getAttribute("aria-valuemax")]).toEqual(["560", "900"]);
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

it("Splitter keeps the stored size when the divider is clicked while a larger minimum holds the pane down", async () => {
  const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({ width: 1000, height: 1004 } as DOMRect);
  try {
    saveSplit("z", 400);
    await act(async () => root.render(
      <Splitter id="z" direction="column" fixed="b" defaultSize={260} minA={800} minB={32}>
        {[<div key="a">A</div>, <div key="b">B</div>]}
      </Splitter>));
    const bar = container.querySelector('[role="separator"]')!;
    expect(bar.getAttribute("aria-valuenow")).toBe("200");
    await act(async () => {
      bar.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, clientY: 800 }));
      bar.dispatchEvent(new MouseEvent("pointerup", { bubbles: true, clientY: 800 }));
    });
    expect(localStorage.getItem("ion.layout.v1.z")).toBe("400");
    // Dragged away and back to where it was: the pane returns to its stored size once there is room.
    await act(async () => {
      bar.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, clientY: 800 }));
      bar.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientY: 850 }));
    });
    expect(bar.getAttribute("aria-valuenow")).toBe("150");
    await act(async () => { bar.dispatchEvent(new MouseEvent("pointerup", { bubbles: true, clientY: 800 })); });
    await act(async () => root.render(
      <Splitter id="z" direction="column" fixed="b" defaultSize={260} minA={500} minB={32}>
        {[<div key="a">A</div>, <div key="b">B</div>]}
      </Splitter>));
    expect(bar.getAttribute("aria-valuenow")).toBe("400");
    // A reset stores the default itself, not what fits for now.
    await act(async () => { bar.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    expect(localStorage.getItem("ion.layout.v1.z")).toBe("260");
  } finally {
    rect.mockRestore();
  }
});

it("Splitter keeps the stored size when a key or a drag cannot move a pane held down by a larger minimum", async () => {
  const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({ width: 1000, height: 1004 } as DOMRect);
  const render = (minA: number) => act(async () => root.render(
    <Splitter id="u" direction="column" fixed="b" defaultSize={260} minA={minA} minB={32}>
      {[<div key="a">A</div>, <div key="b">B</div>]}
    </Splitter>));
  const stored = () => localStorage.getItem("ion.layout.v1.u");
  try {
    saveSplit("u", 400);
    await render(800);
    const bar = container.querySelector('[role="separator"]')!;
    const key = (name: string) => act(async () => { bar.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true })); });
    expect(bar.getAttribute("aria-valuenow")).toBe("200");
    await key("ArrowUp");
    expect(stored()).toBe("400");
    await act(async () => {
      bar.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, clientY: 800 }));
      bar.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientY: 740 }));
      bar.dispatchEvent(new MouseEvent("pointerup", { bubbles: true, clientY: 740 }));
    });
    expect(stored()).toBe("400");
    await render(500);
    expect(bar.getAttribute("aria-valuenow")).toBe("400");
    // A key that does move the pane stores where it went.
    await render(800);
    await key("ArrowDown");
    expect(stored()).toBe("184");
  } finally {
    rect.mockRestore();
  }
});

it("Splitter keeps its panes as they were while it is hidden, so they come back fitted", async () => {
  const observers = new Set<() => void>();
  vi.stubGlobal("ResizeObserver", class {
    constructor(private readonly report: () => void) {}
    observe() { observers.add(this.report); }
    disconnect() { observers.delete(this.report); }
  });
  let height = 1004;
  const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(() => ({ width: 1000, height }) as DOMRect);
  try {
    await act(async () => root.render(
      <Splitter id="h" direction="column" fixed="b" defaultSize={400} minA={800} minB={32}>
        {[<div key="a">A</div>, <div key="b">B</div>]}
      </Splitter>));
    const bar = container.querySelector('[role="separator"]')!;
    const resize = (px: number) => act(async () => { height = px; for (const report of [...observers]) report(); });
    expect(bar.getAttribute("aria-valuenow")).toBe("200");
    await resize(0);
    expect(bar.getAttribute("aria-valuenow")).toBe("200");
    await resize(904);
    expect(bar.getAttribute("aria-valuenow")).toBe("100");
  } finally {
    rect.mockRestore();
    vi.unstubAllGlobals();
  }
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

it("HelpTip moves up when the bottom of the tab panel around it would cut it off", async () => {
  // The tab panel ends at 600, inside a section that ends at 620; the tip would reach 660.
  const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    return (this.tagName === "SECTION" ? { top: 0, bottom: 620 } : this.getAttribute("role") === "tabpanel" ? { top: 0, bottom: 600 } : { top: 540, bottom: 660 }) as DOMRect;
  });
  try {
    await act(async () => root.render(<section><div role="tabpanel"><HelpTip label="Context">Tokens kept in memory</HelpTip></div></section>));
    await act(async () => { container.querySelector("button")!.focus(); });
    expect(container.querySelector<HTMLElement>('[role="tooltip"]')!.style.marginTop).toBe("-64px");
  } finally {
    rect.mockRestore();
  }
});

it("HelpTip moves down when the top of the box around it would cut it off, and stays level when no box would", async () => {
  // The tabs' box starts at 108 and its tab panel at 132; the tip would start at 85.
  const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    return (this.dataset.box ? { top: 108, bottom: 524 } : this.getAttribute("role") === "tabpanel" ? { top: 132, bottom: 524 } : { top: 85, bottom: 199 }) as DOMRect;
  });
  const margin = async (overflowY: "hidden" | "visible") => {
    await act(async () => root.render(<div key={overflowY} data-box="tabs" style={{ overflowY }}><div role="tabpanel"><HelpTip label="Devices">Device names</HelpTip></div></div>));
    await act(async () => { container.querySelector("button")!.focus(); });
    return container.querySelector<HTMLElement>('[role="tooltip"]')!.style.marginTop;
  };
  try {
    expect(await margin("hidden")).toBe("27px");
    expect(await margin("visible")).toBe("");
  } finally {
    rect.mockRestore();
  }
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
  // The menu is laid over the page, outside the box the button is in.
  expect(container.querySelector('[role="menu"]')).toBeNull();
  expect(document.body.textContent).toContain("In use by the server");
  const del = Array.from(document.querySelectorAll('[role="menuitem"]')).find((e) => e.textContent?.includes("Delete")) as HTMLElement;
  await act(async () => { del.click(); });
  expect(blocked).not.toHaveBeenCalled();
  const go = Array.from(document.querySelectorAll('[role="menuitem"]')).find((e) => e.textContent?.includes("Go")) as HTMLElement;
  await act(async () => { go.click(); });
  expect(allowed).toHaveBeenCalledTimes(1);
});

it("ActionMenu is used by keyboard: focus on the first item, arrows, Enter, focus back on ⋯", async () => {
  const picked: string[] = [];
  const items: MenuItem[] = [
    { id: "busy", label: "Delete model…", disabledReason: "Wait for the download to finish.", onSelect: () => picked.push("busy") },
    { id: "rename", label: "Rename", onSelect: () => picked.push("rename") },
    { id: "folder", label: "Show in folder", onSelect: () => picked.push("folder") },
  ];
  await act(async () => root.render(<ActionMenu items={items} label="Row actions" />));
  const trigger = container.querySelector('button[aria-label="Row actions"]') as HTMLButtonElement;
  const menuItems = () => [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')];
  const key = async (key: string, init: KeyboardEventInit = {}) => {
    await act(async () => { document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init })); });
  };
  trigger.focus();
  await act(async () => { trigger.click(); });
  // Focus moves to the first item that can run; a disabled one is still reached by the arrows,
  // so its reason can be read.
  expect(document.activeElement?.textContent).toBe("Rename");
  await key("ArrowDown");
  expect(document.activeElement?.textContent).toBe("Show in folder");
  await key("ArrowDown");
  expect(document.activeElement?.textContent).toContain("Delete model…");
  await key("End");
  expect(document.activeElement?.textContent).toBe("Show in folder");
  await key("Home");
  expect(document.activeElement?.textContent).toContain("Delete model…");
  await key("ArrowUp");
  expect(document.activeElement?.textContent).toBe("Show in folder");
  // Escape closes the menu and gives focus back to the ⋯ button.
  await key("Escape");
  expect(menuItems()).toEqual([]);
  expect(document.activeElement).toBe(trigger);
  // A pick runs the item and gives focus back to the ⋯ button.
  await act(async () => { trigger.click(); });
  await key("ArrowDown");
  await act(async () => { (document.activeElement as HTMLElement).click(); });
  expect(picked).toEqual(["folder"]);
  expect(menuItems()).toEqual([]);
  expect(document.activeElement).toBe(trigger);
  // Tab closes the menu from the ⋯ button's place, so the next Tab goes on from the row.
  await act(async () => { trigger.click(); });
  await key("Tab");
  expect(menuItems()).toEqual([]);
  expect(document.activeElement).toBe(trigger);
});

it("ActionMenu ignores a held key: Enter held on ⋯ opens the menu and picks nothing", async () => {
  const picked = vi.fn();
  await act(async () => root.render(<ActionMenu items={[{ id: "rename", label: "Rename", onSelect: picked }]} label="Row actions" />));
  const trigger = container.querySelector('button[aria-label="Row actions"]') as HTMLButtonElement;
  trigger.focus();
  await act(async () => { trigger.click(); });
  const item = document.activeElement as HTMLElement;
  expect(item.textContent).toBe("Rename");
  // The key's repeats land on the item that took focus: they are not a pick.
  for (const key of ["Enter", " "]) {
    const repeat = new KeyboardEvent("keydown", { key, repeat: true, bubbles: true, cancelable: true });
    await act(async () => { item.dispatchEvent(repeat); });
    expect(repeat.defaultPrevented).toBe(true);
  }
  expect(picked).not.toHaveBeenCalled();
  // A held key on the ⋯ button, once focus is back, does not open the menu again.
  await act(async () => { document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
  expect(document.activeElement).toBe(trigger);
  const held = new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true });
  await act(async () => { trigger.dispatchEvent(held); });
  expect(held.defaultPrevented).toBe(true);
});

it("menuPlace keeps a menu inside the window", () => {
  const view = { width: 1000, height: 600 };
  const size = { width: 160, height: 120 };
  expect(menuPlace({ x: 100, y: 50, alignRight: false }, size, view)).toEqual({ left: 100, top: 50 });
  // A right-click near the right edge, or a ⋯ low in the window, opens the menu where it fits.
  expect(menuPlace({ x: 950, y: 50, alignRight: false }, size, view)).toEqual({ left: 832, top: 50 });
  expect(menuPlace({ x: 300, y: 560, alignRight: true }, size, view)).toEqual({ left: 140, top: 472 });
  expect(menuPlace({ x: 20, y: 2, alignRight: true }, size, view)).toEqual({ left: 8, top: 8 });
});

it("shows a cut text's whole text inside the dialog it is in, where a modal dialog does not cover it", async () => {
  const text = "A long reason. ".repeat(30).trim();
  await act(async () => root.render(<dialog open><FullText text={text} lines={4} /></dialog>));
  const box = container.querySelector<HTMLElement>("[data-full-text]")!;
  Object.defineProperty(box, "scrollHeight", { configurable: true, value: 300 });
  Object.defineProperty(box, "clientHeight", { configurable: true, value: 64 });
  await act(async () => { box.focus(); });
  const tip = document.querySelector<HTMLElement>('[role="tooltip"]')!;
  expect(tip.textContent).toBe(text);
  expect(tip.parentElement).toBe(container.querySelector("dialog"));
});

it("Paged keeps the first item shown in view when its page size changes, and returns to it", async () => {
  const items = Array.from({ length: 9 }, (_, i) => `item ${i + 1}`);
  const render = (size: number) => root.render(
    <Paged items={items} size={size} noun="Item">{(page) => <ul>{page.map((item) => <li key={item}>{item}</li>)}</ul>}</Paged>,
  );
  const shown = () => Array.from(container.querySelectorAll("li")).map((li) => li.textContent);
  await act(async () => { render(3); });
  const picker = container.querySelector<HTMLSelectElement>("select[aria-label='Item shown']")!;
  await act(async () => {
    picker.value = "2";
    picker.dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(shown()).toEqual(["item 7", "item 8", "item 9"]);

  await act(async () => { render(2); });
  expect(shown()).toEqual(["item 7", "item 8"]);
  await act(async () => { render(4); });
  expect(shown()).toEqual(["item 5", "item 6", "item 7", "item 8"]);
  await act(async () => { render(3); });
  expect(shown()).toEqual(["item 7", "item 8", "item 9"]);
});

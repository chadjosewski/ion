// @vitest-environment jsdom
// The server log keeps its newest lines in view when its pane changes height, unless the reader scrolled up.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useAppStore } from "../store/appStore";
import { LogPanel } from "./LogPanel";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let container: HTMLDivElement;
let root: Root;
let resized: (() => void)[];
const previous = useAppStore.getState();

beforeEach(() => {
  resized = [];
  vi.stubGlobal("ResizeObserver", class {
    constructor(private report: () => void) {}
    observe() { resized.push(this.report); }
    disconnect() { resized = resized.filter((r) => r !== this.report); }
  });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(previous);
  vi.unstubAllGlobals();
});

/** The open log's body, 1000 px (or `content`) of lines in a box `height` px high. While `hide` has
 *  it hidden it has no layout box: its heights and offset read 0 and offset writes are lost, but the
 *  offset it had comes back when it shows again, as a browser keeps it. `rerender` renders the panel
 *  again with its page shown or not. */
async function open(height: number): Promise<{
  body: HTMLElement;
  setHeight(px: number, report?: boolean): void;
  setContent(px: number): void;
  hide(hidden: boolean): void;
  rerender(shown: boolean): Promise<void>;
}> {
  useAppStore.setState({ logs: [{ ts: 1, stream: "stderr", message: "line" }] as never });
  await act(async () => root.render(<LogPanel collapsed={false} onToggle={() => {}} autostart={false} />));
  const body = container.querySelector<HTMLElement>(".scroll-shown")!;
  let now = height;
  let content = 1000;
  let hidden = false;
  let top = 0;
  Object.defineProperty(body, "scrollHeight", { configurable: true, get: () => (hidden ? 0 : content) });
  Object.defineProperty(body, "clientHeight", { configurable: true, get: () => (hidden ? 0 : now) });
  Object.defineProperty(body, "scrollTop", {
    configurable: true,
    get: () => (hidden ? 0 : top),
    set: (value: number) => { if (!hidden) top = value; },
  });
  return {
    body,
    setHeight: (px, report = true) => { now = px; if (report) resized.forEach((observer) => observer()); },
    setContent: (px) => { content = px; },
    hide: (value) => { hidden = value; },
    rerender: (shown) => act(async () => root.render(<LogPanel collapsed={false} onToggle={() => {}} autostart={false} shown={shown} />)),
  };
}
const scrollTo = (body: HTMLElement, top: number) => act(async () => {
  body.scrollTop = top;
  body.dispatchEvent(new Event("scroll", { bubbles: true }));
});

it("shows the newest line again when its pane gets lower", async () => {
  const { body, setHeight } = await open(300);
  await scrollTo(body, 700);
  setHeight(100);
  // To its end, as for a new line; a browser stops at 900 there.
  expect(body.scrollTop).toBe(1000);
});

it("stays where the reader scrolled up to when its pane changes height", async () => {
  const { body, setHeight } = await open(300);
  await scrollTo(body, 700);
  await scrollTo(body, 200);
  setHeight(100);
  expect(body.scrollTop).toBe(200);
});

it("goes on following when the last new line's scroll event comes after its pane got lower", async () => {
  const { body, setHeight } = await open(300);
  await scrollTo(body, 700);
  // The event finds the end out of view, though the reader scrolled nowhere.
  setHeight(100, false);
  await scrollTo(body, 700);
  setHeight(100);
  expect(body.scrollTop).toBe(1000);
  // A scroll up from there is the reader's, however short of the top; back at the end it follows again.
  await scrollTo(body, 860);
  setHeight(80);
  expect(body.scrollTop).toBe(860);
  await scrollTo(body, 920);
  setHeight(60);
  expect(body.scrollTop).toBe(1000);
});

const addLine = () => act(async () => {
  useAppStore.setState((s) => ({ logs: [...s.logs, { ts: 2, stream: "stderr", message: "another line" }] as never }));
});

it("returns to its newest line when its page shows again after lines came while hidden", async () => {
  const { body, setContent, hide, rerender } = await open(300);
  await scrollTo(body, 700);
  hide(true);
  await rerender(false);
  setContent(1200);
  await addLine();
  // Shown again, before any resize report: the page showing is enough.
  hide(false);
  await rerender(true);
  expect(body.scrollTop).toBe(1200);
});

it("a reader who scrolled up stays put across a page switch, even after a scroll event while hidden", async () => {
  const { body, setContent, hide, rerender } = await open(300);
  await scrollTo(body, 700);
  await scrollTo(body, 200);
  hide(true);
  await rerender(false);
  // A hidden box's scroll event reads it at its end, though the reader scrolled nowhere.
  await act(async () => { body.dispatchEvent(new Event("scroll", { bubbles: true })); });
  setContent(1200);
  await addLine();
  hide(false);
  await rerender(true);
  // A browser reports the box's size again when it shows.
  await act(async () => { resized.forEach((observer) => observer()); });
  expect(body.scrollTop).toBe(200);
});

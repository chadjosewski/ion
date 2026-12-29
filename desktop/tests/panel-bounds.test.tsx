// @vitest-environment jsdom
// The server panel's bounded parts, as rendered: one notice slot above the tabs, Fit check's
// one-at-a-time notices and decisions, the paged lists of a decision panel, Basics' and Generation's
// one-line rows and texts, and the whole text of a cut text on keyboard focus. jsdom lays nothing out, so these check structure and reach, not
// pixel fit; the fit is measured in a browser against Home's TOP_ROW_MIN.
import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, type AdvancedOptions, type ControlGroup, type Decision, type DecisionAction, type ExtensionValues, type LaunchCheck, type ServerConfig, type StopReason } from "../src/api/tauri";
import { GenerationFields, RuntimeFields } from "../src/components/AdvancedOptionsFields";
import { DecisionPanel, RestartPreview, StopReasonPanel } from "../src/components/DecisionPanel";
import { ExtensionControlsView } from "../src/components/ExtensionControls";
import { CONTROLS_PANEL, defaultSavedNotice, NOTICE_RANK, TopCardContainer, TopCardView, type Notice } from "../src/components/home/TopCard";
import { FullText } from "../src/components/ui/FullText";
import type { CheckQueue } from "../src/lib/checkQueue";
import type { TopCard } from "../src/lib/homeModel";
import type { RowView } from "../src/lib/rowState";
import { useAppStore } from "../src/store/appStore";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(null) }));

let container: HTMLDivElement;
let root: Root;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await act(async () => { root.unmount(); });
  container.remove();
});
const render = (node: ReactNode) => act(async () => { root.render(node); });
const all = <T extends Element>(selector: string, scope: ParentNode = container) => [...scope.querySelectorAll<T>(selector)];
const pick = (select: HTMLSelectElement, value: number | string) => act(async () => {
  select.value = String(value);
  select.dispatchEvent(new Event("change", { bubbles: true }));
});
const options = (select: Element | null) => all<HTMLOptionElement>("option", select!).map((o) => o.textContent);

const finding = (i: number) => ({ field: `field_${i}`, value: String(i), provenance: null, limit: null, text: `Finding text ${i}.` });
const refusal = (extra: Partial<Decision> = {}): Decision => ({ outcome: "refuse", transient: false, blocks_save: false, headline: "Needs more memory.", findings: [], actions: [], working: [], ...extra });
const stop: StopReason = { headline: "Example stop.", findings: [], working: [], immediate: false };
const view = (kind: RowView["kind"], extra: Partial<RowView> = {}): RowView => ({ kind, text: "", context: 32768, rechecking: false, pending: false, checkedAt: null, ...extra });
const cfg = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080 };
const fields = { basics: <div>BASICS</div>, runtime: <div>RUNTIME</div>, generation: <div>GENERATION</div>, placement: <div>PLACEMENT</div> };
type ViewProps = ComponentProps<typeof TopCardView>;
const props = (extra: Partial<ViewProps> = {}): ViewProps => ({
  card: { kind: "config", rowId: "setup:p1", config: cfg, label: "Last used", setupName: "Long context" }, kind: "preset", view: view("fits"), decision: null,
  canStart: true, format: "GGUF", badge: null, fields, tab: "basics", onTab() {}, menu: [], running: null, switchCheck: null, stopping: null, previous: null,
  onStart() {}, onStop() {}, onRecheck() {}, onAction() {}, onStartPrevious() {}, onUpdate() {}, onCreate() {}, onCopyKey() {}, onClearSelection() {}, ...extra,
});

const note = (id: string, rank: number, extra: Partial<Notice> = {}): Notice => ({ id, rank, label: id, text: `${id} text.`, tone: "text-zinc-400", ...extra });
const confirm = vi.fn();
const containerNotices = (): Notice[] => [
  note("stopped", NOTICE_RANK.stopped),
  defaultSavedNotice("Auto-start still launches the previous default."),
  note("progress", NOTICE_RANK.progress, { text: "", line: <ol aria-label="Start progress"><li>Starting engine</li></ol> }),
  note("exit", NOTICE_RANK.exit, { role: "alert" }),
  note("error", NOTICE_RANK.error, { role: "alert" }),
  note("bind", NOTICE_RANK.bind, { role: "alert", actions: <button type="button" onClick={confirm}>Confirm start</button> }),
];
/** Every notice a configuration card can hold at once, in the order the slot shows them. */
const ORDER = ["bind", "error", "exit", "policy-stop", "stopping", "previous", "progress", "default-saved", "stopped", "tight", "note-0", "note-1"];
const admitted: ViewProps["decision"] = {
  outcome: "admit", transient: false, blocks_save: false, headline: "", actions: [], working: [], applied: [],
  findings: [
    { field: "", value: null, provenance: null, limit: "reduced_context", text: "Tight text." },
    { field: "", value: null, provenance: null, limit: null, text: "First note." },
    { field: "", value: null, provenance: null, limit: null, text: "Second note." },
  ],
};
const everything = (extra: Partial<ViewProps> = {}): ViewProps => props({
  notices: containerNotices(), stopping: "Stopping the running server…", previous: cfg, previousDecision: refusal({ headline: "Previous refused." }),
  stopReason: stop, view: view("tight", { text: "Tight text." }), decision: admitted, ...extra,
});

it("shows one notice above the tabs, the first in order, and counts the rest", async () => {
  for (let from = 0; from < ORDER.length - 1; from++) {
    const shown = ORDER.slice(from);
    const has = (id: string) => shown.includes(id);
    await render(<TopCardView key={from} {...everything({
      notices: containerNotices().filter((n) => has(n.id)), stopping: has("stopping") ? "Stopping the running server…" : null,
      previous: has("previous") ? cfg : null, stopReason: has("policy-stop") ? stop : null,
      view: has("tight") ? view("tight", { text: "Tight text." }) : view("fits"),
      decision: { ...admitted!, findings: admitted!.findings.filter((_, i) => has(["tight", "note-0", "note-1"][i])) },
    })} />);
    const slots = all("[data-notice-slot]");
    expect(slots).toHaveLength(1);
    expect(all("[data-notice]").map((n) => n.getAttribute("data-notice"))).toEqual([shown[0]]);
    const more = slots[0].querySelector("[data-notice-more]")!;
    expect(more.textContent).toBe(shown.length > 1 ? `${shown.length - 1} more` : "Fit check");
    // above the tabs, and no notice text anywhere else while Fit check is closed
    expect(slots[0].compareDocumentPosition(container.querySelector('[role="tablist"]')!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(all("[data-notice-detail]")).toHaveLength(0);
  }
});

it("keeps a notice's buttons on the slot's line, else the first buttons there are, and opens Fit check from the count", async () => {
  const onTab = vi.fn();
  const onStartPrevious = vi.fn();
  await render(<TopCardView {...everything({ onTab, onStartPrevious })} />);
  const slot = container.querySelector("[data-notice-slot]")!;
  expect(slot.querySelector('[role="alert"][data-notice="bind"]')!.textContent).toBe("bind text.");
  expect(all("button", slot).map((b) => b.textContent)).toEqual(["Confirm start", "11 more"]);
  await act(async () => { all<HTMLButtonElement>("button", slot)[0].click(); });
  expect(confirm).toHaveBeenCalledTimes(1);
  await act(async () => { slot.querySelector<HTMLButtonElement>("[data-notice-more]")!.click(); });
  expect(onTab).toHaveBeenCalledWith("fit");

  // An error has no buttons of its own: the offer of the previous configuration stays beside it.
  await render(<TopCardView key="error" {...everything({ onStartPrevious, notices: containerNotices().filter((n) => n.id !== "bind") })} />);
  const errorSlot = container.querySelector("[data-notice-slot]")!;
  expect(errorSlot.querySelector("[data-notice]")!.getAttribute("data-notice")).toBe("error");
  expect(errorSlot.querySelector("[data-notice-actions]")!.getAttribute("data-notice-actions")).toBe("previous");
  await act(async () => { all<HTMLButtonElement>("button", errorSlot).find((b) => b.textContent === "Start the previous configuration")!.click(); });
  expect(onStartPrevious).toHaveBeenCalledTimes(1);
});

it("lists every notice in Fit check, one at a time, with its whole text and its buttons", async () => {
  const onStartPrevious = vi.fn();
  await render(<TopCardView {...everything({ tab: "fit", onStartPrevious })} />);
  // the slot stays on Fit check; its count is no link there
  expect(all("[data-notice-slot] [data-notice]").map((n) => n.getAttribute("data-notice"))).toEqual(["bind"]);
  expect(container.querySelector("[data-notice-more]")!.tagName).toBe("SPAN");
  const picker = () => container.querySelector<HTMLSelectElement>('[data-tab="fit"] select[aria-label="Notice shown"]')!;
  expect(options(picker())).toEqual(ORDER.map((id, i) => `Notice ${i + 1} of ${ORDER.length}: ${
    ({ "policy-stop": "Policy stop", stopping: "Stopping", previous: "Previous configuration", "default-saved": "Auto-Start Default Saved", tight: "Tight", "note-0": "Note 1", "note-1": "Note 2" } as Record<string, string>)[id] ?? id}`));
  const texts: Record<string, string> = {
    bind: "bind text.", error: "error text.", exit: "exit text.", "policy-stop": "Stopped by a launch policy extension: Example stop.", stopping: "Stopping the running server…",
    previous: "Starting the previous configuration: Previous refused.", progress: "Starting engine", "default-saved": "Auto-Start Default SavedAuto-start still launches the previous default.",
    stopped: "stopped text.", tight: "Tight text.", "note-0": "First note.", "note-1": "Second note.",
  };
  for (const [i, id] of ORDER.entries()) {
    await pick(picker(), i);
    const details = all("[data-notice-detail]");
    expect(details.map((d) => d.getAttribute("data-notice-detail"))).toEqual([id]);
    expect(details[0].textContent).toContain(texts[id]);
    // a text notice is held to four lines and takes keyboard focus
    if (!["progress", "default-saved"].includes(id)) {
      const text = details[0].querySelector<HTMLElement>("[data-full-text]")!;
      expect([text.tabIndex, text.className.includes("line-clamp-4")]).toEqual([0, true]);
    }
  }
  // the bind confirmation's button is in the slot, so Fit check does not repeat it; the offer's is here
  await pick(picker(), ORDER.indexOf("bind"));
  expect(all('[data-notice-detail] button')).toHaveLength(0);
  await pick(picker(), ORDER.indexOf("previous"));
  await act(async () => { container.querySelector<HTMLButtonElement>("[data-notice-detail] button")!.click(); });
  expect(onStartPrevious).toHaveBeenCalledTimes(1);
  expect(all("button").filter((b) => b.textContent === "Confirm start")).toHaveLength(1);
});

it("shows one panel at a time in Fit check, with a picker naming each", async () => {
  const onAction = vi.fn();
  const use: DecisionAction = { label: "Use 8,192 tokens", patch: [] };
  await render(<TopCardView {...props({
    tab: "fit", view: view("doesnt_fit", { text: "Card refused." }), canStart: false, onAction,
    decision: { ...refusal({ headline: "Card refused.", actions: [use] }), applied: [] },
    lastStartRefusal: refusal({ headline: "Kept refusal." }), previous: cfg, previousDecision: refusal({ headline: "Previous refused." }), stopReason: stop,
    restart: <div data-decision-panel>RESTART PREVIEW</div>, measure: <div data-decision-panel>MEASURE</div>,
  })} />);
  const picker = () => container.querySelector<HTMLSelectElement>('select[aria-label="Panel shown"]')!;
  expect(options(picker())).toEqual([
    "Panel 1 of 6: Measure this model", "Panel 2 of 6: This configuration", "Panel 3 of 6: The last start was refused",
    "Panel 4 of 6: Starting the previous configuration", "Panel 5 of 6: Stopped by a launch policy extension", "Panel 6 of 6: If you restart the server now",
  ]);
  const expected = ["MEASURE", "Card refused.", "Kept refusal.", "Previous refused.", "Example stop.", "RESTART PREVIEW"];
  for (const [i, text] of expected.entries()) {
    await pick(picker(), i);
    const panels = all("[data-decision-panel]");
    expect(panels).toHaveLength(1);
    expect(panels[0].textContent).toContain(text);
  }
  // the card's own refusal carries the actions; without Measure it is the panel shown first
  await pick(picker(), 1);
  await act(async () => { all<HTMLButtonElement>("[data-decision-panel] button").find((b) => b.textContent === use.label)!.click(); });
  expect(onAction).toHaveBeenCalledWith(use);
  // a new first panel is the one shown, whatever was picked: Measure just opened
  await render(<TopCardView key="measure" {...props({ tab: "fit", lastStartRefusal: refusal({ headline: "Kept refusal." }), stopReason: stop })} />);
  await pick(picker(), 1);
  expect(all("[data-decision-panel]")[0].textContent).toContain("Example stop.");
  await render(<TopCardView key="measure" {...props({ tab: "fit", lastStartRefusal: refusal({ headline: "Kept refusal." }), stopReason: stop, measure: <div data-decision-panel>MEASURE</div> })} />);
  expect(all("[data-decision-panel]").map((p) => p.textContent)).toEqual(["MEASURE"]);
  // one decision: no picker
  await render(<TopCardView key="one" {...props({ tab: "fit", stopReason: stop })} />);
  expect(container.querySelector('select[aria-label="Panel shown"]')).toBeNull();
  expect(all("[data-decision-panel]")).toHaveLength(1);
});

it("shows the launch policy controls as the last panel, one row at a time, and keeps what was typed in a hidden row", async () => {
  const control = (i: number) => ({ key: `c${i}`, label: `Control ${i}`, help: `Help ${i}.`, kind: { type: "integer" as const, min: 0, max: 100 }, default: null, restart: "needs_restart" as const, provenance: null });
  const groups: ControlGroup[] = [
    { extension_id: "example.policy", problem: "A problem with this extension.", controls: [1, 2, 3, 4, 5, 6, 7].map(control) },
    { extension_id: "other.policy", problem: null, controls: [8].map(control) },
  ];
  const validity = vi.fn();
  let values: ExtensionValues = {};
  const view = (extra: Partial<ViewProps> = {}) => (
    <TopCardView {...props({ tab: "fit", ...extra, controls: (
      <ExtensionControlsView bounded groups={groups} values={values} onChange={(next) => { values = next; }} onValidity={validity}
        marks={{ "extensions/example.policy/c5": "Too high for this launch." }} />
    ), controlsMarked: true })} />
  );
  await render(view());
  // no decision: the controls are the panel, with no panel picker
  expect(container.querySelector('select[aria-label="Panel shown"]')).toBeNull();
  const rows = () => container.querySelector<HTMLSelectElement>('select[aria-label="Controls shown"]')!;
  expect(options(rows())).toEqual(["Controls 1–3 of 7: example.policy", "Controls 4–6 of 7: example.policy · marked", "Control 7 of 7: example.policy", "Control 1 of 1: other.policy"]);
  const shown = () => all<HTMLInputElement>("[data-control-rows] input").filter((i) => !i.closest("[hidden]")).map((i) => i.id);
  expect(shown()).toEqual(["ext-example.policy-c1", "ext-example.policy-c2", "ext-example.policy-c3"]);
  expect(all("[data-control-rows] input")).toHaveLength(8);
  // each text of a row is held: the label and the finding to one line, the problem and the help to two
  const cell = container.querySelector("#ext-example\\.policy-c1")!.parentElement!;
  expect(cell.querySelector("label")!.className).toContain("truncate");
  expect(cell.querySelector<HTMLElement>("[id$='-help'] [data-full-text]")!.className).toContain("line-clamp-2");
  expect(container.querySelector<HTMLElement>('[role="alert"] [data-full-text]')!.className).toContain("line-clamp-2");

  // an invalid draft in a row stays, and keeps counting as invalid, while another row shows
  const first = container.querySelector<HTMLInputElement>("#ext-example\\.policy-c1")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(first, "999");
    first.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(validity).toHaveBeenLastCalledWith("ext:example.policy/c1", false);
  await pick(rows(), 1);
  expect(shown()).toEqual(["ext-example.policy-c4", "ext-example.policy-c5", "ext-example.policy-c6"]);
  expect(container.querySelector("#ext-example\\.policy-c5-message")!.textContent).toBe("Too high for this launch.");
  expect(container.querySelector<HTMLInputElement>("#ext-example\\.policy-c1")!.value).toBe("999");
  expect(validity).not.toHaveBeenCalledWith("ext:example.policy/c1", true);

  // with a decision: it shows first, the controls are the last panel, named and marked in the picker, and stay mounted
  await render(view({ stopReason: stop }));
  const panel = () => container.querySelector<HTMLSelectElement>('select[aria-label="Panel shown"]')!;
  expect(options(panel())).toEqual(["Panel 1 of 2: Stopped by a launch policy extension", `Panel 2 of 2: ${CONTROLS_PANEL} · marked`]);
  expect(all("[data-decision-panel]")).toHaveLength(1);
  expect(container.querySelector("[data-fit-controls]")!.hasAttribute("hidden")).toBe(true);
  expect(container.querySelector<HTMLInputElement>("#ext-example\\.policy-c1")!.value).toBe("999");
  await pick(panel(), 1);
  expect(all("[data-decision-panel]")).toHaveLength(0);
  expect(container.querySelector("[data-fit-controls]")!.hasAttribute("hidden")).toBe(false);
  expect(validity).not.toHaveBeenCalledWith("ext:example.policy/c1", true);
});

it("a card without Fit check picks the notice in the slot itself, and shows the stop's panel", async () => {
  const running = { owner: "sign_in" as const, model: "m", endpoint: "127.0.0.1:8080", context: null, engine: "llamacpp" as const, keyStatus: null, phase: null };
  await render(<TopCardView {...props({
    card: { kind: "running", owner: "sign_in", rowId: null }, running, stopReason: stop,
    notices: [note("stop-note", NOTICE_RANK.stopping, { text: "Stopping the server…" }), note("error", NOTICE_RANK.error, { role: "alert" }), defaultSavedNotice("Still the previous default.")],
  })} />);
  expect(all("[data-notice-slot]")).toHaveLength(1);
  expect(container.querySelector("[data-notice-more]")).toBeNull();
  const picker = () => container.querySelector<HTMLSelectElement>('[data-notice-slot] select[aria-label="Notice shown"]')!;
  expect(options(picker())).toEqual(["Notice 1 of 3: Error", "Notice 2 of 3: stop-note", "Notice 3 of 3: Auto-Start Default Saved"].map((t) => t.replace("Error", "error")));
  const shown = () => all("[data-notice]").map((n) => [n.getAttribute("data-notice"), n.textContent]);
  expect(shown()).toEqual([["error", "error text."]]);
  await pick(picker(), "stop-note");
  expect(shown()).toEqual([["stop-note", "Stopping the server…"]]);
  await pick(picker(), "default-saved");
  expect(shown()).toEqual([["default-saved", "Auto-Start Default SavedStill the previous default."]]);
  // each shown text takes keyboard focus
  expect(container.querySelector<HTMLElement>("[data-notice] [data-full-text]")!.tabIndex).toBe(0);
  expect(all("[data-decision-panel]").map((p) => p.textContent)).toEqual(["Stopped by a launch policy extensionExample stop."]);
});

it("pages a decision's findings, table rows and actions, so every one is reachable and the panel has a greatest height", async () => {
  const onAction = vi.fn();
  const actions: DecisionAction[] = Array.from({ length: 5 }, (_, i) => ({ label: `Action ${i + 1}`, patch: [] }));
  const working = [{ title: "Memory", rows: Array.from({ length: 9 }, (_, i) => ({ label: `Row ${i + 1}`, value: `${i + 1} GB` })) }, { title: "Other", rows: [{ label: "Only", value: "1" }] }];
  await render(<DecisionPanel decision={refusal({ headline: "Headline.", findings: Array.from({ length: 5 }, (_, i) => finding(i + 1)), working, actions })} onAction={onAction} />);
  const picker = (noun: string) => container.querySelector<HTMLSelectElement>(`select[aria-label="${noun} shown"]`)!;
  const headline = container.querySelector<HTMLElement>("[data-decision-panel] > [data-full-text]")!;
  expect([headline.textContent, headline.tabIndex, headline.className.includes("line-clamp-2")]).toEqual(["Headline.", 0, true]);

  expect(options(picker("Finding"))).toEqual(["Findings 1–2 of 5", "Findings 3–4 of 5", "Finding 5 of 5"]);
  const seen: string[] = [];
  for (let page = 0; page < 3; page++) {
    await pick(picker("Finding"), page);
    const items = all<HTMLElement>('[data-paged="Finding"] li [data-full-text]');
    expect(items.length).toBeLessThanOrEqual(2);
    for (const item of items) {
      expect([item.tabIndex, item.className.includes("line-clamp-2")]).toEqual([0, true]);
      seen.push(item.textContent!);
    }
  }
  expect(seen).toEqual([1, 2, 3, 4, 5].map((i) => `field_${i} ${i}: Finding text ${i}.`));

  expect(options(picker("Table"))).toEqual(["Table 1 of 4: Memory (1 of 3)", "Table 2 of 4: Memory (2 of 3)", "Table 3 of 4: Memory (3 of 3)", "Table 4 of 4: Other"]);
  const rows: string[] = [];
  for (let page = 0; page < 4; page++) {
    await pick(picker("Table"), page);
    expect(all("table")).toHaveLength(1);
    const shown = all("tbody tr").map((r) => r.textContent!);
    expect(shown.length).toBeLessThanOrEqual(4);
    rows.push(...shown);
  }
  expect(rows).toEqual([...Array.from({ length: 9 }, (_, i) => `Row ${i + 1}${i + 1} GB`), "Only1"]);

  expect(options(picker("Action"))).toEqual(["Actions 1–2 of 5", "Actions 3–4 of 5", "Action 5 of 5"]);
  for (let page = 0; page < 3; page++) {
    await pick(picker("Action"), page);
    const buttons = all<HTMLButtonElement>('[data-paged="Action"] button');
    expect(buttons.length).toBeLessThanOrEqual(2);
    for (const button of buttons) await act(async () => { button.click(); });
  }
  expect(onAction.mock.calls.map(([a]) => a.label)).toEqual(actions.map((a) => a.label));

  // a short decision has no picker at all
  await render(<DecisionPanel key="short" decision={refusal({ findings: [finding(1), finding(2)], working: [{ title: "T", rows: working[0].rows.slice(0, 4) }], actions: actions.slice(0, 2) })} onAction={onAction} />);
  expect(all("select")).toHaveLength(0);
  expect([all("li").length, all("tbody tr").length, all("button").length]).toEqual([2, 4, 2]);
});

it("bounds the stop reason and the restart preview the same way", async () => {
  await render(<StopReasonPanel reason={{ ...stop, findings: Array.from({ length: 3 }, (_, i) => finding(i + 1)) }} />);
  expect(options(container.querySelector('select[aria-label="Finding shown"]'))).toEqual(["Findings 1–2 of 3", "Finding 3 of 3"]);
  expect(container.querySelector<HTMLElement>("[data-decision-panel] > [data-full-text]")!.className).toContain("line-clamp-2");

  const record = (words: string[][]) => ({ preset: null, engine: "llamacpp" as const, program: "/e/llama-server", program_source: "settings" as const,
    args: words.map((w) => ({ provenance: "launch" as const, words: w, note: null })), env: [], config_files: [] });
  const check = { ...refusal({ outcome: "admit", headline: "" }), applied: [], launch: record(Array.from({ length: 6 }, (_, i) => [`--new-${i}`])) };
  await render(<RestartPreview key="restart" check={check as never} running={record(Array.from({ length: 5 }, (_, i) => [`--old-${i}`])) as never} />);
  const lines = container.querySelector<HTMLSelectElement>('select[aria-label="Line shown"]')!;
  expect(options(lines)).toEqual(["Lines 1–4 of 11", "Lines 5–8 of 11", "Lines 9–11 of 11"]);
  expect(all('[data-paged="Line"] li')).toHaveLength(4);
  await pick(lines, 2);
  expect(all('[data-paged="Line"] li').map((li) => li.textContent)).toEqual(["+ this launch: --new-3", "+ this launch: --new-4", "+ this launch: --new-5"]);
});

it("shows a cut text whole in a tooltip on keyboard focus, and not when nothing is cut", async () => {
  const text = "A long text. ".repeat(40).trim();
  await render(<><FullText text={text} lines={2} /><FullText text="Short." /><FullText text="A cell." stop="cut" /></>);
  const [long, short, cell] = all<HTMLElement>("[data-full-text]");
  const sizes = (el: HTMLElement, scroll: number, client: number) => {
    Object.defineProperty(el, "scrollHeight", { configurable: true, value: scroll });
    Object.defineProperty(el, "clientHeight", { configurable: true, value: client });
  };
  sizes(long, 320, 32);
  expect(document.querySelector('[role="tooltip"]')).toBeNull();
  await act(async () => { long.focus(); });
  const tip = document.querySelector<HTMLElement>('[role="tooltip"]')!;
  expect(tip.textContent).toBe(text);
  expect(long.getAttribute("aria-describedby")).toBe(tip.id);
  expect(tip.style.position).toBe("fixed");
  expect(container.contains(tip)).toBe(false);
  await act(async () => { long.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
  expect(document.querySelector('[role="tooltip"]')).toBeNull();
  await act(async () => { long.blur(); long.focus(); });
  expect(document.querySelector('[role="tooltip"]')).not.toBeNull();
  await act(async () => { long.blur(); });
  expect(document.querySelector('[role="tooltip"]')).toBeNull();
  expect(long.hasAttribute("aria-describedby")).toBe(false);

  // a text that fits is a tab stop without a tooltip
  expect(short.tabIndex).toBe(0);
  await act(async () => { short.focus(); });
  expect(document.querySelector('[role="tooltip"]')).toBeNull();

  // stop="cut": a tab stop only while it is cut short
  expect(cell.hasAttribute("tabindex")).toBe(false);
  Object.defineProperty(cell, "scrollWidth", { configurable: true, value: 300 });
  Object.defineProperty(cell, "clientWidth", { configurable: true, value: 100 });
  await render(<><FullText text={text} lines={2} /><FullText text="Short." /><FullText text="A cell." stop="cut" /></>);
  expect(cell.tabIndex).toBe(0);
  await act(async () => { cell.focus(); });
  expect(document.querySelector('[role="tooltip"]')!.textContent).toBe("A cell.");
});

it("keeps the launch policy controls shown while an edit in them takes the card's refusal away and back", async () => {
  const controls = <div><input id="ctl" aria-label="Control" /></div>;
  const shownCard = (decision: Decision | null, context?: string) => <TopCardView {...props({ tab: "fit", decision, controls, context })} />;
  const panel = () => container.querySelector<HTMLSelectElement>('select[aria-label="Panel shown"]')!;
  const controlsShown = () => !container.querySelector("[data-fit-controls]")!.hasAttribute("hidden");
  await render(shownCard(refusal()));
  expect(options(panel())).toEqual(["Panel 1 of 2: This configuration", `Panel 2 of 2: ${CONTROLS_PANEL}`]);
  await pick(panel(), 1);
  expect(controlsShown()).toBe(true);
  // An edit in a control is pending: the refusal leaves, then the same refusal comes back.
  await render(shownCard(null));
  expect(controlsShown()).toBe(true);
  await render(shownCard(refusal()));
  expect(controlsShown()).toBe(true);
  expect(panel().value).toBe("1");

  // A refusal in a new context is a new first panel: it shows first...
  await render(shownCard(refusal(), "If you restart the server now"));
  expect(controlsShown()).toBe(false);
  expect(panel().value).toBe("0");
  // ...unless the user is typing in the controls: the control being edited stays shown.
  await pick(panel(), 1);
  container.querySelector<HTMLInputElement>("#ctl")!.focus();
  await render(shownCard(null));
  await render(shownCard(refusal()));
  expect(controlsShown()).toBe(true);
  expect(document.activeElement?.id).toBe("ctl");
});

/** Everything on a tab that is neither a field row nor a text held to one line, by its text ("<tag>"
 *  without one). A row counts as one line, as index.css lays it out, except a box that takes a
 *  line of its own below the control (data-field-block): what is in it is looked at too. */
const others = (el: Element): string[] => {
  if (el.matches(".sr-only, [data-full-text].truncate")) return [];
  if (el.matches("[data-field-row]")) return [...el.querySelectorAll("[data-field-block]")].flatMap(others);
  const ownText = [...el.childNodes].some((child) => child.nodeType === Node.TEXT_NODE && child.textContent!.trim() !== "");
  return ownText || el.children.length === 0 ? [el.textContent!.trim() || `<${el.localName}>`] : [...el.children].flatMap(others);
};

describe("Basics in its worst state", () => {
  // Each field row is one line, and every text beside, over or under the rows is one line too, so
  // the tab's height does not follow what a launch policy or a saved value says. Measured in a
  // browser at the panel's narrowest, where every row is a line of its own, that leaves room for
  // llama.cpp's eight and for no ninth, in windows 696 and 978 px high.
  // MLX has three rows and room for two more.
  const MOST_ROWS = { llamacpp: 8, mlx: 5 };
  /** Longer than any line of the panel holds. */
  const long = (field: string) => `${field}: ${"the policy explains why it does not accept this value. ".repeat(8).trim()}`;
  const FIELDS = ["model_path", "host", "port", "ctx_size", "n_gpu_layers", "threads", "extra_args", "advanced/model_alias", "advanced/mmproj"];
  const config: ServerConfig = { model_path: "/m/a", host: "0.0.0.0", port: 8080, ctx_size: 4096, n_gpu_layers: 9, threads: 8, extra_args: "--alias 'a b'", advanced: { model_alias: "short", mmproj: "D:/m/mmproj.gguf" }, extensions: {} };
  const RESPLIT = "Start reads this saved value differently now. It passes: [--alias] [a b] Split at whitespace alone, as ion used to, they were: [--alias] ['a] [b'] Edit them if the old words are what you meant.";

  let spies: { mockRestore(): void }[] = [];
  beforeEach(() => {
    useAppStore.setState(useAppStore.getInitialState(), true);
    // Every text counts as cut short: jsdom lays nothing out.
    spies = [
      vi.spyOn(Element.prototype, "scrollWidth", "get").mockReturnValue(300),
      vi.spyOn(api, "listControls").mockResolvedValue([]),
      vi.spyOn(api, "getAdvancedCapabilities").mockResolvedValue({ model_alias: [], mmproj: [] }),
      vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({}),
      vi.spyOn(api, "checkExtraArgs").mockResolvedValue({ problem: null, resplit: { now: ["--alias", "a b"], before: ["--alias", "'a", "b'"] } }),
    ];
  });
  afterEach(async () => {
    await act(async () => { useAppStore.setState(useAppStore.getInitialState(), true); });
    for (const spy of spies) spy.mockRestore();
  });

  /** Renders Basics with every field marked; `transient` draws the marks as notes, not as errors. */
  async function renderBasics(engine: "llamacpp" | "mlx", running: boolean, transient = false): Promise<HTMLElement> {
    const check: LaunchCheck = { ...refusal({ transient }), findings: FIELDS.map((field) => ({ ...finding(0), field, text: long(field) })) };
    const queue: CheckQueue = {
      setConfigs() {}, setRevision() {}, revision: () => "r1", recheck() {}, hold() {}, idle: async () => {},
      answer: (id) => (id === "top" ? { check, error: null, revision: "r1", transientSince: transient ? Date.now() : null, checkedAt: 1 } : null),
      pending: () => false, subscribe: () => () => {}, stop() {},
    };
    const card: TopCard = running
      ? { kind: "running", owner: "managed", rowId: "setup:p1", config, setupName: "Long context" }
      : { kind: "config", rowId: "setup:p1", config, label: "Selected", setupName: "Long context" };
    useAppStore.setState({ platform: { os: engine === "mlx" ? "macos" : "windows", engine } });
    if (running) useAppStore.setState({ server: { id: 3, phase: "ready", pid: 42, stop_error: null, config } });
    await render(<TopCardContainer card={card} queue={queue} signIn={null} signInConfig={null} tab="basics"
      onConfigChange={() => {}} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />);
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
    return container.querySelector<HTMLElement>('[data-tab="basics"]')!;
  }

  /** Those others, all ion's own words, so their height is known and was measured. */
  const KNOWN = {
    llamacpp: ["Connection · needs restart", "This host can listen beyond this computer. Starting requires confirmation and an engine API key.", "llama.cpp options · needs restart"],
    mlx: ["Connection · needs restart", "MLX can serve only on this computer. Choose a loopback host such as 127.0.0.1.",
      "Local access: Chat clients on this Mac can connect to MLX. Connections from other computers are not supported because MLX has no incoming API-key authentication. Hugging Face tokens authorize model downloads; they do not protect this server.",
      "MLX options · needs restart"],
  };

  it.each([
    ["llamacpp", false, false], ["llamacpp", false, true], ["llamacpp", true, false],
    ["mlx", false, false], ["mlx", false, true], ["mlx", true, false],
  ] as const)("holds every row and text to one line (%s, running: %s, notes: %s)", async (engine, running, transient) => {
    const basics = await renderBasics(engine, running, transient);
    // The state is the worst one: every mark this engine has a place for, the warning and the host's.
    const shown = engine === "mlx" ? ["model_path", "host", "port", "extra_args"] : FIELDS;
    for (const field of shown) expect(basics.textContent).toContain(long(field));
    expect(basics.textContent).toContain("Start reads this saved value differently now.");
    expect(basics.querySelector("[role=note]")).not.toBeNull();

    expect(others(basics)).toEqual(KNOWN[engine]);
    const controls = all<HTMLElement>("input,select,textarea", basics);
    expect(controls.filter((control) => !control.closest("[data-field-row]")).map((control) => control.id)).toEqual([]);
    const rows = all("[data-field-row]", basics);
    expect(rows.slice(0, 4).map((row) => row.querySelector("label")!.textContent)).toEqual(["Host", "Port", ...(engine === "mlx" ? ["Extra arguments"] : ["Model name", "Picture file"])]);
    expect(rows.length).toBeLessThanOrEqual(MOST_ROWS[engine]);
  });

  it.each([[false, "an error"], [true, "a note"]] as const)("draws the marks of Host, Port, Model name and Picture file alike (notes: %s), as %s", async (transient) => {
    const basics = await renderBasics("llamacpp", false, transient);
    for (const [field, id] of [["host", "top-card-host"], ["port", "top-card-port"], ["advanced/model_alias", "advanced-model_alias"], ["advanced/mmproj", "advanced-mmproj"]]) {
      const input = basics.querySelector<HTMLInputElement | HTMLSelectElement>(`#${id}`)!;
      const message = [...input.parentElement!.children].find((el) => el !== input && el.textContent === long(field))!;
      // An error takes the place of the override source (index.css); a note stands beside it.
      expect([field, input.getAttribute("aria-invalid"), message.hasAttribute("data-field-alert")]).toEqual([field, String(!transient), !transient]);
      expect(message.className).toContain(transient ? "text-zinc-400" : "text-rose-400");
      expect([field, input.className.includes("border-rose-500/50")]).toEqual([field, !transient]);
      // Beside a note the value and the note get more of the line; otherwise the rows line up with those below.
      expect([field, input.parentElement!.className.includes("flex-[3_1_0%]")]).toEqual([field, transient]);
    }
  });

  it("gives the Host value a line of its own, and its whole text as a tooltip", async () => {
    const basics = await renderBasics("llamacpp", false, true);
    const input = basics.querySelector<HTMLInputElement>("#top-card-host")!;
    // jsdom has no widths: with the wider control beside a note (above), this is what gives the value
    // its room, which a browser run measures.
    expect(input.closest("[data-field-row]")!.parentElement!.className).not.toContain("grid-cols");
    expect(input.title).toBe("0.0.0.0");
  });

  it("does not let Host or Port be edited while the card is locked", async () => {
    const basics = await renderBasics("llamacpp", false);
    const disabled = () => ["host", "port"].map((field) => basics.querySelector<HTMLInputElement>(`#top-card-${field}`)!.disabled);
    expect(disabled()).toEqual([false, false]);
    await act(async () => { useAppStore.setState({ serverBusy: true }); });
    expect(disabled()).toEqual([true, true]);
  });

  it.each(["llamacpp", "mlx"] as const)("shows each held text whole on keyboard focus, and reads a field's with its field (%s)", async (engine) => {
    const basics = await renderBasics(engine, false);
    const held = all<HTMLElement>("[data-full-text]", basics);
    const note = "Blank fields use the defaults from Settings. Saved with setups.";
    for (const text of [long("model_path"), long("host"), long("port"), RESPLIT, ...(engine === "mlx" ? [] : [note])]) {
      const box = held.find((el) => el.title === text)!;
      expect([text, box?.tabIndex]).toEqual([text, 0]);
      await act(async () => { box.focus(); });
      expect(document.querySelector('[role="tooltip"]')?.textContent).toBe(text);
      await act(async () => { box.blur(); });
    }
    for (const field of ["host", "port"]) {
      const input = basics.querySelector(`#top-card-${field}`)!;
      const described = input.getAttribute("aria-describedby")!.split(" ").map((id) => document.getElementById(id)!);
      expect(described.map((el) => el.textContent)).toEqual(expect.arrayContaining([long(field), "Override source: this launch"]));
      // Only the text's own tooltip: a second one on the box around it would lie over it.
      expect(described.map((el) => el.title)).not.toContain(long(field));
      expect(input.closest("[data-field-row]")!.querySelector(`button[aria-label^="Help: "]`)).not.toBeNull();
    }
  });
});

describe("Generation in its worst state", () => {
  // As on Basics, each field row is one line. Measured in a browser with the panel at its narrowest,
  // where every row is a line of its own, llama.cpp's twelve leave room for three more in a window
  // 696 px high and in one 978 px high; a fourth needs a new measurement.
  const MOST_ROWS = 15;
  const KEYS = [
    "temperature", "top_p", "top_k", "min_p", "repeat_penalty", "presence_penalty", "frequency_penalty", "seed", "max_tokens", "stop_strings",
  ];
  const long = "The engine explains this option at length. ".repeat(12).trim();
  const values: AdvancedOptions = {
    temperature: 1, top_p: 0.5, top_k: 5, min_p: 0.1, repeat_penalty: 1.1, presence_penalty: 0.1, frequency_penalty: 0.1,
    seed: 1, max_tokens: 100, stop_strings: ["a", "b", "c"], reasoning: "off", reasoning_budget: 20,
  };
  const NOTE = "Unused with Off, unless a model thinks anyway.";

  afterEach(() => { vi.restoreAllMocks(); });
  async function renderGeneration(limit: number, unsupported: string[] = []): Promise<HTMLElement> {
    vi.spyOn(Element.prototype, "scrollWidth", "get").mockReturnValue(300);
    const keys = [...KEYS, "reasoning", "reasoning_budget"].filter((key) => !unsupported.includes(key));
    vi.spyOn(api, "getAdvancedCapabilities").mockResolvedValue(Object.fromEntries(keys.map((key) => [key, []])));
    vi.spyOn(api, "getAdvancedDetails").mockResolvedValue(Object.fromEntries(keys.map((key) => [key, { description: long, server_default: long, source: "engine_default", needs_restart: true }])));
    await render(<GenerationFields llama value={{ ...values, reasoning_budget: limit }} onChange={() => {}} onValidity={() => {}} />);
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
    return container;
  }

  it.each([["a note beside the limit", 20], ["an error there", -2]] as const)("holds every row to one line (%s)", async (_, limit) => {
    const tab = await renderGeneration(limit, ["min_p"]);
    const rows = all("[data-field-row]", tab);
    expect(rows.slice(-2).map((row) => row.querySelector("label")!.textContent)).toEqual(["Thinking", "Thinking limit (tokens)"]);
    expect(rows.length).toBeLessThanOrEqual(MOST_ROWS);
    expect(all("input,select,textarea", tab).filter((control) => !control.closest("[data-field-row]"))).toEqual([]);
    expect(others(tab)).toEqual([
      "This setup contains options the current engine cannot use. Clear unsupported overrides",
      "Generation · needs restartServer defaults; clients can supply their own in each request.",
    ]);
  });

  it("holds the note beside the limit to its line, gives it room, and shows it whole on keyboard focus", async () => {
    const tab = await renderGeneration(20);
    const input = tab.querySelector<HTMLInputElement>("#advanced-reasoning_budget")!;
    const note = all<HTMLElement>("[data-full-text]", tab).find((el) => el.title === NOTE)!;
    expect(note.tabIndex).toBe(0);
    expect(input.getAttribute("aria-describedby")!.split(" ").map((id) => document.getElementById(id)!.textContent)).toContain(NOTE);
    expect(input.parentElement!.className).toContain("flex-[3_1_0%]");
    await act(async () => { note.focus(); });
    expect(document.querySelector('[role="tooltip"]')?.textContent).toBe(NOTE);
  });
});

describe("Runtime in its worst state", () => {
  // Measured as Generation is: llama.cpp's fifteen rows leave room for one more in a window 696 px high
  // and in one 978 px high; a second needs a new measurement.
  const MOST_ROWS = 16;
  const values: AdvancedOptions = {
    batch_size: 2048, ubatch_size: 512, flash_attention: "on", cache_type_k: "q8_0", cache_type_v: "q8_0", cache_ram_mib: 8192, context_checkpoints: 8,
    parallel: 2, kv_unified: true, kv_unified_per_slot: 32768, split_mode: "layer", n_cpu_moe: 8, cpu_moe: true, load_mode: "mmap", spec_type: "ngram-mod",
  };
  const NAMED: Record<string, string[]> = {
    flash_attention: ["on"], cache_type_k: ["q8_0"], cache_type_v: ["q8_0"], split_mode: ["layer"], load_mode: ["mmap"], spec_type: ["ngram-mod"],
  };

  afterEach(() => { vi.restoreAllMocks(); });

  it.each([["every option", []], ["an option the engine lacks", ["parallel"]], ["none of them", Object.keys(values)]] as const)("holds every row to one line (%s)", async (_, lacking) => {
    const keys = Object.keys(values).filter((key) => !(lacking as readonly string[]).includes(key));
    vi.spyOn(api, "getAdvancedCapabilities").mockResolvedValue(Object.fromEntries(keys.map((key) => [key, NAMED[key] ?? []])));
    vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({});
    await render(<RuntimeFields llama value={values} onChange={() => {}} onValidity={() => {}} placement={false} />);
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
    const rows = all("[data-field-row]");
    expect(rows.at(-1)!.querySelector("label")!.textContent).toBe("Repeated text");
    expect(rows).toHaveLength(Object.keys(values).length);
    expect(rows.length).toBeLessThanOrEqual(MOST_ROWS);
    expect(all("input,select,textarea").filter((control) => !control.closest("[data-field-row]"))).toEqual([]);
    // The button stands on the title's own line, where it takes no height.
    expect(others(container).filter((text) => !text.startsWith("Runtime · needs restart"))).toEqual(lacking.length > 0 ? ["Clear unsupported overrides"] : []);
  });
});

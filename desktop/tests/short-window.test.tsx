// @vitest-environment jsdom
// The short mode: under 978 px of window height the pages are denser and some messages move or hold
// fewer lines, so everything still shows at the 696 px floor. Nothing is left out.
import { readFileSync } from "node:fs";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type AutostartStatus, type ControlGroup, type Decision, type PolicyStopStatus, type ServerConfig } from "../src/api/tauri";
import { GenerationFields } from "../src/components/AdvancedOptionsFields";
import { DecisionPanel } from "../src/components/DecisionPanel";
import { ExtensionControlsView } from "../src/components/ExtensionControls";
import { SettingsConflictNotice } from "../src/components/SettingsConflictNotice";
import { ExtraArgsField, QUOTING_HINT } from "../src/components/ExtraArgsField";
import { OpenChatButton } from "../src/components/OpenChatButton";
import { PolicyStopNotice } from "../src/components/PolicyStopNotice";
import { StatusBar } from "../src/components/StatusBar";
import { TopCardView, type RunningServer } from "../src/components/home/TopCard";
import { SHORT_WINDOW } from "../src/lib/shortWindow";
import { Home } from "../src/pages/Home";
import { Settings } from "../src/pages/Settings";
import { Autostart } from "../src/pages/settings/Autostart";
import { useAppStore } from "../src/store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();
/** Resizes the stubbed window: short or not. */
let resize: (short: boolean) => void;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const listeners = new Set<() => void>();
  let matches = true;
  vi.stubGlobal("matchMedia", (media: string) => ({
    media,
    get matches() { return media === SHORT_WINDOW && matches; },
    addEventListener: (_: string, listener: () => void) => listeners.add(listener),
    removeEventListener: (_: string, listener: () => void) => listeners.delete(listener),
  }));
  resize = (short) => { matches = short; for (const listener of [...listeners]) listener(); };
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(previous);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const render = (node: React.ReactNode) => act(async () => root.render(node));
const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });

it("has one threshold: the hook's, the variant's and the field rows'", () => {
  const css = readFileSync("src/index.css", "utf8");
  const height = /\(max-height: ([\d.]+px)\)/.exec(SHORT_WINDOW)![1];
  expect([...css.matchAll(/@media \(max-height: ([\d.]+px)\)/g)].map((m) => m[1])).toEqual([height, height]);
  expect(css).toContain(`@custom-variant short (@media (max-height: ${height}));`);
});

it("shows the status bar's errors on one line, whole on focus, and one line each in a taller window", async () => {
  await render(<StatusBar errors={["First failure.", "Second failure."]} />);
  const strip = () => container.querySelector("header > div:last-child")!;
  expect(strip().children).toHaveLength(1);
  const text = strip().querySelector<HTMLElement>("[tabindex]")!;
  expect(text.textContent).toBe("First failure. Second failure.");
  expect(text.className).toContain("truncate");
  await act(async () => resize(false));
  expect([...strip().children].map((line) => line.textContent)).toEqual(["First failure.", "Second failure."]);
});

it("starts a LAN server's chat line with the address, since one line cuts its end", async () => {
  const url = "http://192.0.2.20:8080/";
  await render(<OpenChatButton endpoint="192.0.2.20:8080" engine="llamacpp" className="" />);
  const line = () => container.querySelector<HTMLElement>("[data-full-text]")!;
  expect(line().textContent).toBe(`Open ${url} in your browser. ion opens the chat page only on a loopback address.`);
  await act(async () => resize(false));
  expect(line().textContent).toBe(`ion opens the chat page only on a loopback address. Open ${url} in your browser.`);
});

it("shows Home's error over Your models, also while the models could not be read", async () => {
  vi.spyOn(api, "listAllModels").mockRejectedValue(new Error("No folder."));
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [], default_id: null, last_used: null });
  // The Settings read never answers, so the panes wait for it: the error shows all the same.
  vi.spyOn(api, "getSettings").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, serverBusy: false, pathsBusy: false });
  await render(<Home />);
  await flush();
  const right = container.querySelector('[role="separator"][aria-orientation="vertical"]')!.nextElementSibling!;
  const banner = () => [...container.querySelectorAll<HTMLElement>('[role="alert"]')].filter((el) => el.textContent?.includes("ion could not list the models."));
  expect(container.textContent).toContain("Loading…");
  expect(banner()).toHaveLength(1);
  expect(right.contains(banner()[0])).toBe(true);
  expect(banner()[0].querySelector<HTMLElement>("[tabindex]")!.tabIndex).toBe(0);
  await act(async () => resize(false));
  expect(banner()).toHaveLength(1);
  expect(right.contains(banner()[0])).toBe(false);
});

it("pages a decision closer: one finding, three table rows and one action at a time", async () => {
  const decision: Decision = {
    outcome: "refuse", transient: false, blocks_save: true, headline: "Needs more memory.",
    findings: [1, 2, 3].map((n) => ({ limit: "memory", field: `field_${n}`, value: null, provenance: null, text: `Finding text ${n}` })),
    actions: [1, 2].map((n) => ({ label: `Action ${n}`, patch: [] })),
    working: [{ title: "Working", rows: [1, 2, 3, 4].map((n) => ({ label: `Row ${n}`, value: `${n}` })) }],
  };
  await render(<DecisionPanel decision={decision} onAction={() => {}} />);
  const shown = () => [container.querySelectorAll("li").length, container.querySelectorAll("tr").length,
    [...container.querySelectorAll("button")].filter((b) => b.textContent?.startsWith("Action")).length];
  expect(shown()).toEqual([1, 3, 1]);
  expect(container.querySelector('[aria-label="Finding shown"]')!.querySelectorAll("option")).toHaveLength(3);
  expect(container.querySelector('[aria-label="Action shown"]')!.querySelectorAll("option")).toHaveLength(2);
  expect(container.querySelector('[aria-label="Table shown"]')!.querySelectorAll("option")).toHaveLength(2);
  await act(async () => resize(false));
  expect(shown()).toEqual([2, 4, 2]);
});

it("puts Connect a chat client beside the running MLX server's buttons", async () => {
  const config: ServerConfig = { model_path: "/m/a", host: "127.0.0.1", port: 8080, extensions: {} };
  const running: RunningServer = { owner: "managed", model: "a", endpoint: "127.0.0.1:8080", context: null, engine: "mlx", keyStatus: null, phase: "ready" };
  const onTab = vi.fn();
  await render(
    <TopCardView card={{ kind: "running", owner: "managed", rowId: "model:/m/a", config, setupName: null }} kind="model"
      view={{ kind: "fits", text: "", context: null, rechecking: false, pending: false, checkedAt: null }} decision={null} canStart
      format="MLX" badge={null} fields={{ basics: <div>BASICS</div>, runtime: null, generation: null, placement: null }} tab="basics" onTab={onTab} menu={[]}
      running={running} switchCheck={null} stopping={null} previous={null}
      onStart={() => {}} onStop={() => {}} onRecheck={() => {}} onAction={() => {}} onStartPrevious={() => {}} onUpdate={() => {}} onCreate={() => {}}
      onCopyKey={() => {}} onClearSelection={() => {}} />,
  );
  const chat = () => [...container.querySelectorAll("button")].filter((b) => b.textContent === "Connect a chat client");
  const stop = [...container.querySelectorAll("button")].find((b) => b.textContent === "Stop")!;
  expect(chat()).toHaveLength(1);
  expect(chat()[0].parentElement).toBe(stop.parentElement);
  await act(async () => chat()[0].click());
  expect(onTab).toHaveBeenCalledWith("fit");
  await act(async () => resize(false));
  expect(chat()).toHaveLength(1);
  expect(chat()[0].parentElement).not.toBe(stop.parentElement);
});

it("keeps the stop strings' picker and editor 24 px high, the least a click target has", async () => {
  vi.spyOn(api, "getAdvancedCapabilities").mockResolvedValue({ stop_strings: [] });
  vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({});
  await render(<GenerationFields value={{ stop_strings: ["a"] }} onChange={() => {}} onValidity={() => {}} />);
  await flush();
  for (const control of container.querySelectorAll("#advanced-stop_strings :is(select, textarea)")) expect([...control.classList]).toContain("short:h-6");
  expect(container.querySelectorAll("#advanced-stop_strings :is(select, textarea)")).toHaveLength(2);
});

it("clips the tabs' box without making it a scroller, which a focus could move", async () => {
  expect(readFileSync("src/components/home/TopCard.tsx", "utf8")).toContain('<div ref={box} className="relative min-h-0 flex-1 overflow-clip">');
});

it("names the policy extension once, in the picker, and holds its texts to a line", async () => {
  const control = (n: number) => ({ key: `c${n}`, label: `Control ${n}`, help: `Help ${n}.`, kind: { type: "integer" as const, min: 0, max: 9 }, default: null, restart: "needs_restart" as const, provenance: null });
  const group = (controls: number[]): ControlGroup => ({ extension_id: "example.policy", problem: "A problem.", controls: controls.map(control) });
  const view = (controls: number[]) => <ExtensionControlsView bounded groups={[group(controls)]} values={{}} onChange={() => {}} onValidity={() => {}} />;
  const headings = () => [...container.querySelectorAll("[data-control-rows] [role='group'] > div")].filter((el) => el.textContent === "example.policy").length;
  const texts = () => [...container.querySelectorAll<HTMLElement>("[data-control-rows] [data-full-text]")];

  await render(view([1, 2, 3, 4]));
  const picker = container.querySelector<HTMLSelectElement>('select[aria-label="Controls shown"]')!;
  expect([...picker.options].map((option) => option.textContent)).toEqual(["Controls 1–3 of 4: example.policy", "Control 4 of 4: example.policy"]);
  expect(headings()).toBe(0);
  // Every row stays mounted, and each group keeps its name.
  expect(container.querySelectorAll("[data-control-rows] input")).toHaveLength(4);
  expect(container.querySelectorAll('[role="group"][aria-label="example.policy"]')).toHaveLength(2);
  expect(texts().map((text) => [text.className.includes("truncate"), text.tabIndex])).toEqual(texts().map(() => [true, 0]));
  expect(texts().map((text) => text.textContent)).toEqual(["A problem.", "Help 1.", "Help 2.", "Help 3.", "A problem.", "Help 4."]);

  // Without a picker nothing else names the extension, so its heading stays.
  await render(view([1]));
  expect(container.querySelector('select[aria-label="Controls shown"]')).toBeNull();
  expect(headings()).toBe(1);

  await act(async () => resize(false));
  await render(view([1, 2, 3, 4]));
  expect(headings()).toBe(2);
  expect(texts().every((text) => text.className.includes("line-clamp-2"))).toBe(true);
});

it("holds Server defaults' extra-arguments messages to one line, whole on focus", async () => {
  vi.spyOn(api, "checkExtraArgs").mockRejectedValue({ error: { code: "fixture", retryable: true, message: "Not now." } });
  await render(<ExtraArgsField value="--jinja" placeholder="" onChange={() => {}} onValidity={() => {}} clamp />);
  await flush();
  const warning = () => container.querySelector<HTMLElement>('[role="status"] [data-full-text]')!;
  expect(warning().textContent).toContain("Argument validation unavailable.");
  expect([warning().className.includes("truncate"), warning().tabIndex]).toEqual([true, 0]);
  await act(async () => resize(false));
  expect(warning().className).toContain("line-clamp-2");
});

it("holds a Settings conflict's values to one line, whole on focus", async () => {
  const pages = Array.from({ length: 16 }, (_, i) => `https://host-${i}.example`).join(" ");
  await render(<SettingsConflictNotice open={[{ field: "allowed_web_pages", base: null, theirs: pages, yours: null }]} baseKnown disabled={false} onChoose={() => {}} />);
  const values = [...container.querySelectorAll<HTMLElement>("[data-full-text]")];
  expect(values.map((value) => [value.title, value.className.includes("truncate")])).toEqual([[pages, true], ["not set", true]]);
});

it("joins the quoting hint to the warning about a saved value that splits otherwise now", async () => {
  vi.spyOn(api, "checkExtraArgs").mockResolvedValue({ problem: null, resplit: { now: ["a b"], before: ["'a", "b'"] } });
  await render(<ExtraArgsField value="'a b'" placeholder="" onChange={() => {}} onValidity={() => {}} clamp />);
  await flush();
  const texts = () => [...container.querySelectorAll<HTMLElement>("[data-full-text]")].map((text) => text.title);
  expect(texts()).toHaveLength(1);
  expect(texts()[0]).toContain("Start reads this saved value differently now.");
  expect(texts()[0]).toContain(QUOTING_HINT);
});

it("keeps every Paths field, hint and notice in its order, with two fields to a line", async () => {
  const paths = { models_dir: "/m", venv_path: null, llama_server_path: "/e", presets_path: "/p.json", settings_path: "/s.json" };
  vi.spyOn(api, "getPaths").mockResolvedValue(paths);
  vi.spyOn(api, "getEnvironmentInfo").mockResolvedValue({ ...paths, app_version: "0.0.0", log_dir: "/logs", file_log: false });
  vi.spyOn(api, "getUnusedEnginePath").mockResolvedValue("/old-engine");
  vi.spyOn(api, "forgetUnusedEnginePath").mockRejectedValue({ error: { code: "fixture", retryable: true, message: "Refused." } });
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, pathsBusy: false });
  await render(<Settings />);
  await flush();
  const section = container.querySelector<HTMLElement>('[data-settings-section="paths"]')!;
  const button = (text: string) => [...section.querySelectorAll("button")].find((b) => b.textContent === text)!;
  const labels = [...section.querySelectorAll("label")];
  expect(labels.map((label) => label.textContent)).toEqual(["Models folder", "llama-server binary", "Presets file", "Settings file"]);
  for (const label of labels) {
    const input = section.querySelector(`#${label.htmlFor}`)!;
    expect(section.querySelector(`#${input.getAttribute("aria-describedby")}`)!.textContent).not.toBe("");
  }
  // The fields' grid: a field takes one column, everything else the whole line.
  const grid = labels[0].parentElement!.parentElement!;
  expect(grid.className).toContain("short:grid-cols-2");
  for (const child of grid.children) expect(child.className.includes("short:col-span-2")).toBe(child.querySelector(":scope > label") === null);
  expect(section.textContent).toContain("File logging is unavailable for this session.");

  await act(async () => button("Forget stored path").click());
  await act(async () => button("Confirm forget").click());
  const error = () => section.querySelector<HTMLElement>('[role="status"] [role="alert"] [data-full-text]')!;
  expect([error().className.includes("truncate"), error().tabIndex]).toEqual([true, 0]);
  await act(async () => resize(false));
  expect(error().className).toContain("line-clamp-2");
});

it("holds the policy stop's texts to a line each, whole on focus, with its buttons beside the title", async () => {
  const reason: Decision = { outcome: "refuse", transient: false, blocks_save: false, headline: "Memory pressure stayed high.", findings: [], actions: [], working: [] };
  const stop = { version: 1, fingerprint: "00ff", stopped_at: "2026-11-13T10:00:00Z", reason, applicability: "unknown" } as unknown as PolicyStopStatus;
  await render(<PolicyStopNotice stop={stop} error={null} acknowledgeError="Refused." busy={false} onAcknowledge={() => {}} onRefresh={() => {}} />);
  const texts = () => [...container.querySelectorAll<HTMLElement>("[data-full-text]")];
  const buttons = () => [...container.querySelectorAll("button")];
  const title = () => [...container.querySelectorAll("div")].filter((el) => el.textContent === "Recorded auto-start policy stop").pop()!;
  expect(texts().map((text) => [text.className.includes("truncate"), text.tabIndex])).toEqual([[true, 0], [true, 0], [true, 0]]);
  expect(texts()[1].textContent).toContain("ion could not determine whether this stop applies");
  expect(buttons().map((button) => button.textContent)).toEqual(["Acknowledge stop", "Refresh status"]);
  for (const button of buttons()) expect(title().parentElement!.contains(button)).toBe(true);
  await act(async () => resize(false));
  expect(texts().map((text) => text.className.includes("line-clamp-2"))).toEqual([true, true]);
  expect(container.textContent).toContain("ion could not determine whether this stop applies");
  expect(buttons().map((button) => button.textContent)).toEqual(["Acknowledge stop", "Refresh status"]);
  for (const button of buttons()) expect(title().parentElement!.contains(button)).toBe(false);
});

it("holds Auto-start's stacked notes to a line each", async () => {
  const agent: AutostartStatus = {
    kind: "systemd", installed: false, path: "/unit", label: "unit", loaded: false, bound_preset_name: null, bound_preset_id: null, unit: null,
    conflict: "Another unit is enabled.", file_wait_secs: 300, recovery: false, failed_exit_code: null,
  };
  const nothing = () => {};
  await render(
    <Autostart agent={agent} busy={false} pathsBusy={false} presetsLoaded presetError="Not now." presets={[]} defaultPreset={undefined} pendingInstall={false}
      installNote="The service manager could not be reached." rebindNote="The previous default stays bound." installDecision={null} launcherRefusal={null} policyStop={null}
      policyStopError={null} acknowledgeError={null} policyStopRefreshing={false} acknowledging={false} onInstall={nothing} onRemove={nothing} onRecovery={nothing}
      onTaskStatus={nothing} onRebind={nothing} onAcknowledge={nothing} onRefreshPolicyStop={nothing} onRetryPresets={nothing} />,
  );
  const notes = () => ["Another unit", "The service manager", "Could not load saved presets", "The previous default"]
    .map((start) => [...container.querySelectorAll<HTMLElement>("[data-full-text]")].find((text) => text.textContent!.startsWith(start))!);
  expect(notes().map((note) => [note.className.includes("truncate"), note.tabIndex])).toEqual(notes().map(() => [true, 0]));
  await act(async () => resize(false));
  expect(notes().every((note) => note.className.includes("line-clamp-2"))).toBe(true);
});

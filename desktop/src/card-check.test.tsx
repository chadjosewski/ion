// @vitest-environment jsdom
// The top card's check state as it renders. A kept refusal shows for the configuration, paths and
// Settings it answered, and only a Start's under its own heading. While a server Home can switch
// from runs, the card's check previews the switch: it marks no Options field as an error and blocks
// no save, and it says that it concerns a restart. Home checks again after a Settings save, which
// Settings tells the store of.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, events, type DecisionFinding, type LaunchCheck, type LaunchRecord, type Preset, type ServerConfig, type ServerState, type SignInServer } from "./api/tauri";
import { RESTART_CONTEXT } from "./components/DecisionPanel";
import { LAST_START_REFUSED, PORT_FIELD_ID, TopCardContainer } from "./components/home/TopCard";
import type { CheckQueue } from "./lib/checkQueue";
import { checkKey } from "./lib/launchCheck";
import type { TopCard } from "./lib/homeModel";
import { Home } from "./pages/Home";
import { Settings } from "./pages/Settings";
import { useAppStore, type StartRefusal } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const cfg: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const configCard = (config: ServerConfig = cfg): TopCard => ({ kind: "config", rowId: "setup:p1", config, label: "Selected", setupName: "Long context" });
const admit: LaunchCheck = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const finding = (field: string, text: string): DecisionFinding => ({ field, value: null, provenance: null, limit: null, text });
const refused = (headline: string, findings: DecisionFinding[] = []): LaunchCheck => ({ ...admit, outcome: "refuse", headline, findings });
/** A check that refuses the card's configuration, naming its context size, and would block a save. */
const switchRefusal: LaunchCheck = { ...refused("Needs a restart.", [finding("ctx_size", "Switch finding")]), blocks_save: true };
const launch = (words: string[]): LaunchRecord => ({ engine: "llamacpp", program: "llama-server", program_source: null, args: [{ provenance: "ion", words, note: null }], env: [], config_files: [] });
const ready: ServerState = { id: 3, phase: "ready", pid: 42, stop_error: null, config: { ...cfg, model_path: "/m/old.gguf" } };
const signIn: SignInServer = { endpoint: "127.0.0.1:8080", preset_id: "p0", since: "7" };

/** The card's check queue, answering "top" with `check` (none: no answer yet), checked at `checkedAt`. */
function stubQueue(check: LaunchCheck | null, checkedAt = 1): CheckQueue {
  return {
    setConfigs() {}, setRevision() {}, revision: () => "r1", recheck() {}, hold() {}, idle: async () => {},
    answer: (id) => (id === "top" && check !== null ? { check, error: null, revision: "r1", transientSince: null, checkedAt } : null),
    pending: () => false, subscribe: () => () => {}, stop() {},
  };
}

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "clearServerLog").mockResolvedValue(undefined as never);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(previous, true);
  vi.restoreAllMocks();
});

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const field = (id: string) => container.querySelector<HTMLInputElement>(`#${id}`)!;
const text = () => container.textContent ?? "";
/** The finding or error shown under the field `id`. */
const markOf = (id: string) => document.getElementById(`${id}-message`)?.textContent ?? null;
const panelNames = () => [...container.querySelectorAll<HTMLOptionElement>('select[aria-label="Panel shown"] option')].map((o) => o.textContent);

type CardProps = Parameters<typeof TopCardContainer>[0];
/** Renders the top card; rendering it again with other props is Home passing it other ones. */
async function renderCard(extra: Partial<CardProps> = {}) {
  const props: CardProps = {
    card: configCard(), queue: stubQueue(admit), signIn: null, signInConfig: null,
    onConfigChange() {}, onSaved() {}, onClearSelection() {}, onServersChanged() {}, ...extra,
  };
  await act(async () => root.render(<TopCardContainer {...props} />));
  await flush();
}

/** What the card shows of a kept refusal whose finding names the context size. */
function shown() {
  return {
    marked: field("ctx_size").getAttribute("aria-invalid") === "true" && markOf("ctx_size") === "Too long here.",
    notSaved: container.querySelector('[data-notice="save-refused"]')?.textContent ?? null,
    lastStart: text().includes(LAST_START_REFUSED),
  };
}
const kept = refused("Needs more memory.", [finding("ctx_size", "Too long here.")]);

/** Refuses a Start, or a save, of the card's configuration, through its own button. */
async function refuse(kind: "Start" | "save", extra: Partial<CardProps> = {}) {
  if (kind === "Start") {
    vi.spyOn(api, "startServer").mockResolvedValue({ status: "refused", decision: kept } as never);
    await renderCard(extra);
    await act(async () => buttonNamed("Start server")!.click());
  } else {
    vi.spyOn(api, "updatePreset").mockResolvedValue({ status: "refused", decision: kept } as never);
    // Saved with another context size, so Save to has a change to write.
    await renderCard({ saved: { ...cfg, ctx_size: 4096 }, ...extra });
    await act(async () => buttonNamed('Save to "Long context"')!.click());
  }
  await flush();
  await flush();
}

describe("a kept refusal", () => {
  it("of a Start shows for the configuration it answered, under its own heading, and is no save's", async () => {
    await refuse("Start", { tab: "basics" });
    expect(useAppStore.getState().startOutcome.refusal?.fromStart).toBe(true);
    expect(shown()).toEqual({ marked: true, notSaved: null, lastStart: false });
    expect(buttonNamed("Start server")!.disabled).toBe(true);
    await renderCard({ tab: "fit" });
    expect(shown().lastStart).toBe(true);
    expect(text()).toContain("Needs more memory.");
  });

  it("of a save shows on the notice line for the configuration it answered, never under the last start's heading", async () => {
    await refuse("save", { tab: "basics" });
    expect(useAppStore.getState().startOutcome.refusal?.fromStart).toBe(false);
    expect(shown()).toEqual({ marked: true, notSaved: "Not saved: Needs more memory.", lastStart: false });
    await renderCard({ saved: { ...cfg, ctx_size: 4096 }, tab: "fit" });
    expect(shown().lastStart).toBe(false);
    expect(panelNames()).not.toContain(LAST_START_REFUSED);
  });

  for (const kind of ["Start", "save"] as const) {
    const extra = kind === "save" ? { saved: { ...cfg, ctx_size: 4096 } } : {};
    const hidden = { marked: false, notSaved: null, lastStart: false };

    it(`of a ${kind} hides once Settings are saved`, async () => {
      await refuse(kind, { tab: "basics" });
      expect(shown().marked).toBe(true);
      await act(async () => useAppStore.getState().bumpSettingsRevision());
      await flush();
      expect(shown()).toEqual(hidden);
      await renderCard({ ...extra, tab: "fit" });
      expect(text()).not.toContain("Needs more memory.");
    });

    // A paths save also drops what the last Start left (invalidatePathData); the revision alone
    // already hides the refusal, as the store holds it for the old paths.
    it(`of a ${kind} hides once the paths revision moves`, async () => {
      await refuse(kind, { tab: "basics" });
      expect(shown().marked).toBe(true);
      await act(async () => useAppStore.setState({ pathsRevision: useAppStore.getState().pathsRevision + 1 }));
      await flush();
      expect(useAppStore.getState().startOutcome.refusal).not.toBeNull();
      expect(shown()).toEqual(hidden);
    });

    // Not an edit, which drops the refusal itself: the card is given another configuration of its row.
    it(`of a ${kind} hides on another configuration of the same row`, async () => {
      await refuse(kind, { tab: "basics" });
      expect(shown().marked).toBe(true);
      await renderCard({ ...extra, card: configCard({ ...cfg, port: 9090 }), tab: "basics" });
      expect(useAppStore.getState().startOutcome.refusal).not.toBeNull();
      expect(shown()).toEqual(hidden);
      await renderCard({ ...extra, card: configCard({ ...cfg, port: 9090 }), tab: "fit" });
      expect(text()).not.toContain("Needs more memory.");
    });
  }
});

/** The store holding a kept refusal of the card's configuration on the paths and Settings now. */
function keep(decision: LaunchCheck, fromStart: boolean, after: number | null = 1) {
  const refusal: StartRefusal = { key: checkKey(cfg, "0:0"), decision, after, at: 1, fromStart };
  useAppStore.setState({ startOutcome: { rowId: "setup:p1", error: null, refusal, previous: null } });
}

describe("the check of a switch", () => {
  const saveAsNew = () => buttonNamed("Save as new…")!;

  for (const [owner, server, by] of [["ion's own", ready, null], ["the sign-in", previous.server, signIn]] as const) {
    it(`while ${owner} server runs, marks no field as an error and blocks no save, and says it concerns a restart`, async () => {
      useAppStore.setState({ server });
      await renderCard({ queue: stubQueue(switchRefusal), signIn: by, tab: "basics" });
      expect(buttonNamed("Switch to this")).toBeDefined();
      expect(field("ctx_size").getAttribute("aria-invalid")).toBe("false");
      expect(markOf("ctx_size")).toBe("Switch finding");
      expect(saveAsNew().disabled).toBe(false);
      await renderCard({ queue: stubQueue(switchRefusal), signIn: by, tab: "fit" });
      expect(container.querySelector("[data-decision-panel]")?.textContent).toContain(RESTART_CONTEXT);
    });
  }

  it("with no server to switch from, marks the fields as errors and blocks the saves", async () => {
    await renderCard({ queue: stubQueue(switchRefusal), tab: "basics" });
    expect(buttonNamed("Start server")).toBeDefined();
    expect(field("ctx_size").getAttribute("aria-invalid")).toBe("true");
    expect(markOf("ctx_size")).toBe("Switch finding");
    expect(saveAsNew().disabled).toBe(true);
    await renderCard({ queue: stubQueue(switchRefusal), tab: "fit" });
    expect(container.querySelector("[data-decision-panel]")?.textContent).not.toContain(RESTART_CONTEXT);
  });

  it("is outranked by a Start's own refusal, which marks the fields as errors but blocks no save", async () => {
    useAppStore.setState({ server: ready });
    keep(refused("Port taken.", [finding("port", "Port finding")]), true);
    await renderCard({ queue: stubQueue(switchRefusal), tab: "basics" });
    expect(field(PORT_FIELD_ID).getAttribute("aria-invalid")).toBe("true");
    expect(markOf(PORT_FIELD_ID)).toBe("Port finding");
    expect(field("ctx_size").getAttribute("aria-invalid")).toBe("false");
    expect(markOf("ctx_size")).toBeNull();
    expect(saveAsNew().disabled).toBe(false);
  });

  it("is outranked by a save's own refusal, which is no restart's", async () => {
    useAppStore.setState({ server: ready });
    keep(refused("Saves are paused."), false);
    await renderCard({ queue: stubQueue(switchRefusal), tab: "fit" });
    const panel = container.querySelector("[data-decision-panel]");
    expect(panel?.textContent).toContain("Saves are paused.");
    expect(panel?.textContent).not.toContain(RESTART_CONTEXT);
  });
});

describe("the restart preview", () => {
  const restartPanel = () => panelNames().includes(RESTART_CONTEXT) || text().includes("The running server keeps its settings until it is restarted.");

  it("shows what a restart would start while ion's own server runs a launch that differs", async () => {
    useAppStore.setState({ server: { ...ready, launch: launch(["--ctx-size", "4096"]) } });
    await renderCard({ queue: stubQueue({ ...admit, launch: launch(["--ctx-size", "8192"]) }), tab: "fit" });
    expect(restartPanel()).toBe(true);
    expect(text()).toContain("+ ion: --ctx-size 8192");
  });

  it("shows nothing while the sign-in server runs, or no server", async () => {
    await renderCard({ queue: stubQueue({ ...admit, launch: launch(["--ctx-size", "8192"]) }), signIn, tab: "fit" });
    expect(buttonNamed("Switch to this")).toBeDefined();
    expect(restartPanel()).toBe(false);
    await renderCard({ queue: stubQueue({ ...admit, launch: launch(["--ctx-size", "8192"]) }), tab: "fit" });
    expect(restartPanel()).toBe(false);
  });
});

describe("a Settings save", () => {
  const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };

  it("checks Home's top card again", async () => {
    vi.spyOn(api, "listAllModels").mockResolvedValue([{ name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null }]);
    vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [coding], default_id: null, last_used: null });
    vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
    vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
    vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
    vi.spyOn(api, "signInServer").mockResolvedValue(null);
    const check = vi.spyOn(api, "checkLaunch").mockResolvedValue(admit);
    await act(async () => root.render(<Home />));
    await flush();
    await act(async () => container.querySelector<HTMLButtonElement>('[data-row-id="setup:p1"] button[aria-pressed]')!.click());
    await flush();
    const topChecks = () => check.mock.calls.filter(([config]) => config.ctx_size === 32768).length;
    const before = topChecks();
    expect(before).toBeGreaterThan(0);
    await flush();
    expect(topChecks()).toBe(before);
    await act(async () => useAppStore.getState().bumpSettingsRevision());
    await flush();
    expect(topChecks()).toBeGreaterThan(before);
  });

  it("tells the store, so Home's checks and refusals follow it", async () => {
    vi.spyOn(api, "getEnvironmentInfo").mockResolvedValue({
      models_dir: "/fixture/models", venv_path: null, llama_server_path: null, presets_path: "/fixture/presets.json",
      settings_path: "/fixture/settings.json", app_version: "0.1.0", log_dir: "/fixture/logs", file_log: true,
    });
    const settings = {
      default_host: "127.0.0.1", default_port: 8080, llama_server_path: null,
      ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, recommended_flags: false, allowed_web_pages: null, metrics: false, revision: "r0",
    };
    vi.spyOn(api, "getSettings").mockResolvedValue(settings);
    const update = vi.spyOn(api, "updateSettings").mockResolvedValue({ ...settings, default_port: 8081, revision: "r1" });
    await act(async () => root.render(<Settings />));
    await flush();
    const port = [...container.querySelectorAll<HTMLInputElement>("input[type=number]")].find((input) => input.value === "8080")!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(port, "8081");
      port.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const revision = useAppStore.getState().settingsRevision;
    await act(async () => buttonNamed("Save defaults")!.click());
    await flush();
    expect(update).toHaveBeenCalledTimes(1);
    expect(useAppStore.getState().settingsRevision).toBe(revision + 1);
  });
});

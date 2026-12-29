// @vitest-environment jsdom
// How the top card reads its check: which answer or refusal it shows, how long a refusal "for now"
// stays, what waits on an edit, an invalid value, busy paths, an open question or a missing model,
// and which panels Fit check gets. The card is rendered by itself with a stub of Home's check queue.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, events, type AppliedProposal, type DecisionFinding, type LaunchCheck, type LaunchRecord, type ServerConfig, type ServerState } from "./api/tauri";
import { RESTART_CONTEXT } from "./components/DecisionPanel";
import { cardGate, giveUpOf, LAST_START_REFUSED, PORT_FIELD_ID, TopCardContainer, withGiveUp, withStartRefusal } from "./components/home/TopCard";
import type { CheckQueue } from "./lib/checkQueue";
import { checkKey } from "./lib/launchCheck";
import type { TopCard } from "./lib/homeModel";
import { TRANSIENT_GIVE_UP_MS, type CheckAnswer, type RowView } from "./lib/rowState";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("./components/IonDefaults", async (importOriginal) => ({
  ...await importOriginal<typeof import("./components/IonDefaults")>(),
  useLaunchPolicyFeatures: () => ({ checks_launches: true }),
}));

const cfg: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const configCard = (config: ServerConfig = cfg): TopCard => ({ kind: "config", rowId: "setup:p1", config, label: "Selected", setupName: "Long context" });
const admit: LaunchCheck = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const finding = (field: string, text: string, limit: string | null = null): DecisionFinding => ({ field, value: null, provenance: null, limit, text });
const refused = (headline: string, findings: DecisionFinding[] = []): LaunchCheck => ({ ...admit, outcome: "refuse", headline, findings });
const forNow: LaunchCheck = { ...refused("Still reading the model."), transient: true };
const launch: LaunchRecord = { engine: "llamacpp", program: "llama-server", program_source: null, args: [], env: [], config_files: [] };
const ready: ServerState = { id: 3, phase: "ready", pid: 42, stop_error: null, config: cfg };

const answer = (check: LaunchCheck | null, extra: Partial<CheckAnswer> = {}): CheckAnswer =>
  ({ check, error: null, revision: "r1", transientSince: null, checkedAt: 1, ...extra });
/** Home's check queue at revision r1, answering "top" with `top`. */
const queueOf = (top: CheckAnswer | null, pending = false): CheckQueue => ({
  setConfigs() {}, setRevision() {}, revision: () => "r1", recheck() {}, hold() {}, idle: async () => {},
  answer: (id) => (id === "top" ? top : null), pending: (id) => id === "top" && pending, subscribe: () => () => {}, stop() {},
});

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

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
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const press = async (label: string) => {
  expect(buttonNamed(label)?.disabled).toBe(false);
  await act(async () => buttonNamed(label)!.click());
  await flush();
};
const field = (id: string) => container.querySelector<HTMLInputElement>(`#${id}`)!;
const type = (id: string, value: string) => act(async () => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field(id), value);
  field(id).dispatchEvent(new Event("input", { bubbles: true }));
});
const text = () => container.textContent ?? "";
/** The finding or error shown under the field `id`. */
const markOf = (id: string) => document.getElementById(`${id}-message`)?.textContent ?? null;
const panelNames = () => [...container.querySelectorAll<HTMLOptionElement>('select[aria-label="Panel shown"] option')].map((o) => o.textContent?.replace(/^Panel \d+ of \d+: /, ""));
/** What the Host field says of where its value comes from. */
const hostSource = () => [...field("top-card-host").closest("[data-field-row]")!.querySelectorAll("p")].map((p) => p.textContent).find((t) => t?.startsWith("Override source: "))?.slice("Override source: ".length);

type CardProps = Parameters<typeof TopCardContainer>[0];
/** Renders the top card; rendering it again with other props is Home passing it other ones. */
async function renderCard(extra: Partial<CardProps> = {}) {
  const props: CardProps = {
    card: configCard(), queue: queueOf(answer(admit)), signIn: null, signInConfig: null, tab: "basics",
    onConfigChange() {}, onSaved() {}, onClearSelection() {}, onServersChanged() {}, ...extra,
  };
  await act(async () => root.render(<TopCardContainer {...props} />));
  await flush();
}
/** The store holding a kept refusal of a Start of `config`, made after the answer checked at `after`. */
const keepStartRefusal = (decision: LaunchCheck, config: ServerConfig = cfg, after = 1) => act(async () => {
  useAppStore.setState({ startOutcome: { rowId: "setup:p1", error: null, previous: null, refusal: { key: checkKey(config, "0:0"), decision, after, at: 2, fromStart: true } } });
});

describe("a refusal for now", () => {
  /** Refuses a save of the card's configuration for now, on top of the answer checked at 1. */
  async function refuseForNow() {
    vi.spyOn(api, "updatePreset").mockResolvedValue({ status: "refused", decision: forNow } as never);
    // Saved with another context size, so Save to has a change to write.
    await renderCard({ saved: { ...cfg, ctx_size: 4096 } });
    await press('Save to "Long context"');
    expect(text()).toContain("Still reading the model.");
    expect(buttonNamed("Checking…")!.disabled).toBe(true);
  }

  it("stays while the queue has no answer, ends with a newer one, and does not come back when that one goes", async () => {
    await refuseForNow();
    await renderCard({ queue: queueOf(null) });
    expect(text()).toContain("Still reading the model.");
    await renderCard({ queue: queueOf(answer(admit, { checkedAt: 2 })) });
    expect(text()).not.toContain("Still reading the model.");
    expect(buttonNamed("Start server")!.disabled).toBe(false);
    await renderCard({ queue: queueOf(null) });
    expect(text()).not.toContain("Still reading the model.");
    expect(text()).toContain("checking fit…");
  });

  it("is not shown for another configuration, nor on the way back from it", async () => {
    await refuseForNow();
    await renderCard({ card: configCard({ ...cfg, port: 9090 }) });
    expect(text()).not.toContain("Still reading the model.");
    expect(buttonNamed("Start server")!.disabled).toBe(false);
    await renderCard();
    expect(text()).not.toContain("Still reading the model.");
  });

  it("of the running card's save is not kept for the row's own card once the server ends", async () => {
    vi.spyOn(api, "updatePreset").mockResolvedValue({ status: "refused", decision: forNow } as never);
    useAppStore.setState({ server: ready });
    const card: TopCard = { kind: "running", owner: "managed", rowId: "setup:p1", config: cfg, setupName: "Long context" };
    await renderCard({ card, saved: { ...cfg, ctx_size: 4096 } });
    await press('Save to "Long context"');
    expect(api.updatePreset).toHaveBeenCalledTimes(1);
    await act(async () => useAppStore.setState({ server: useAppStore.getInitialState().server }));
    await renderCard();
    expect(text()).not.toContain("Still reading the model.");
    expect(buttonNamed("Start server")!.disabled).toBe(false);
  });

  it("is not shown for an edit still waiting for its check", async () => {
    vi.spyOn(api, "updatePreset").mockResolvedValue({ status: "refused", decision: forNow } as never);
    await renderCard({ saved: cfg });
    await type(PORT_FIELD_ID, "9090");
    await press('Save to "Long context"');
    expect(api.updatePreset).toHaveBeenCalledTimes(1);
    expect(text()).toContain("checking fit…");
    expect(text()).not.toContain("Still reading the model.");
  });

  it("of a Start reads Checking with its headline", async () => {
    vi.spyOn(api, "startServer").mockResolvedValue({ status: "refused", decision: forNow } as never);
    await renderCard();
    await press("Start server");
    expect(text()).toContain("Still reading the model.");
    expect(text()).not.toContain("Couldn't check");
    expect(buttonNamed("Checking…")!.disabled).toBe(true);
  });

  it("that ends a switch reads Can't check, and goes once the previous configuration is started", async () => {
    vi.useFakeTimers();
    const pass = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
    const click = async (label: string) => { await act(async () => buttonNamed(label)!.click()); await pass(0); };
    vi.spyOn(api, "checkLaunch").mockResolvedValue(admit);
    vi.spyOn(api, "stopServer").mockImplementation(async () => { useAppStore.setState({ server: { ...ready, phase: "stopped" } }); });
    const start = vi.spyOn(api, "startServer").mockResolvedValue({ status: "refused", decision: forNow } as never);
    useAppStore.setState({ server: { ...ready, config: { ...cfg, model_path: "/m/b.gguf" } } });
    await act(async () => root.render(<TopCardContainer card={configCard()} queue={queueOf(answer(admit))} signIn={null} signInConfig={null} tab="basics"
      onConfigChange={() => {}} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />));
    await click("Switch to this");
    await pass(TRANSIENT_GIVE_UP_MS + 5000);
    expect(text()).toContain("Couldn't check: Still reading the model.");
    // The Start of the previous configuration does not answer.
    start.mockImplementation(() => new Promise(() => {}));
    await click("Start the previous configuration");
    expect(start).toHaveBeenLastCalledWith(expect.objectContaining({ model_path: "/m/b.gguf" }), false, null);
    expect(text()).not.toContain("Still reading the model.");
  });
});

describe("an edit still waiting for its check", () => {
  it("hides what the last check found", async () => {
    await renderCard({ queue: queueOf(answer(refused("Too large.", [finding("ctx_size", "Context is too large.")]))) });
    expect(markOf("ctx_size")).toBe("Context is too large.");
    await type(PORT_FIELD_ID, "9090");
    expect(markOf("ctx_size")).toBeNull();
    expect(text()).toContain("checking fit…");
  });

  it("shows no Start's refusal, neither on the fields nor under its heading", async () => {
    await renderCard();
    await type(PORT_FIELD_ID, "9090");
    await keepStartRefusal(refused("Needs more memory.", [finding("ctx_size", "Context is too large.")]), { ...cfg, port: 9090 });
    expect(field(PORT_FIELD_ID).value).toBe("9090");
    expect(markOf("ctx_size")).toBeNull();
    await renderCard({ tab: "fit" });
    expect(text()).not.toContain(LAST_START_REFUSED);
  });
});

it("keeps a save's refusal on its field once the edit it was made with has its check", async () => {
  vi.spyOn(api, "updatePreset").mockResolvedValue({ status: "refused", decision: refused("Not saved.", [finding("ctx_size", "Context is too large.")]) } as never);
  const onConfigChange = vi.fn();
  await renderCard({ saved: cfg, onConfigChange });
  await type(PORT_FIELD_ID, "9090");
  await press('Save to "Long context"');
  expect(markOf("ctx_size")).toBe("Context is too large.");
  await act(async () => { await vi.waitFor(() => expect(onConfigChange).toHaveBeenCalledTimes(1), { timeout: 5000 }); });
  const edited: ServerConfig = onConfigChange.mock.calls[0][0];
  expect(edited.port).toBe(9090);
  await renderCard({ saved: cfg, onConfigChange, card: configCard(edited), queue: queueOf(answer(admit, { checkedAt: 2 })) });
  expect(markOf("ctx_size")).toBe("Context is too large.");
});

it("shows a refused Start in place of the refusal its card's check held, until a newer answer", async () => {
  await keepStartRefusal(refused("Needs more memory."));
  await renderCard({ queue: queueOf(answer(refused("Too large."))), tab: "fit" });
  expect(text()).toContain(LAST_START_REFUSED);
  expect(panelNames()).toEqual([]);
  expect(text()).not.toContain("Too large.");
  await renderCard({ queue: queueOf(answer(refused("Too large."), { checkedAt: 2 })), tab: "fit" });
  expect(panelNames()).toEqual(["This configuration", LAST_START_REFUSED]);
});

it("reads nothing from a check whose answer is an error", async () => {
  await renderCard({ queue: queueOf(answer({ ...admit, findings: [finding("ctx_size", "Context is near the limit.")] }, { error: "The check did not run." })) });
  expect(text()).toContain("Setup problem: The check did not run.");
  expect(markOf("ctx_size")).toBeNull();
});

it("says Checking again while the queue has the card's next check under way", async () => {
  await renderCard({ queue: queueOf(answer(admit), true) });
  expect(buttonNamed("Checking again…")!.disabled).toBe(true);
  expect(buttonNamed("Check again")).toBeUndefined();
  await renderCard();
  expect(buttonNamed("Check again")!.disabled).toBe(false);
});

it("shows the running card's own refused check in Fit check, whatever kind of refusal it is", async () => {
  useAppStore.setState({ server: ready });
  const card: TopCard = { kind: "running", owner: "managed", rowId: "setup:p1", config: cfg, setupName: "Long context" } as TopCard;
  await renderCard({ card, queue: queueOf(answer(refused("Measure it first.", [finding("model_path", "Not measured.", "unmeasured")]))), tab: "fit" });
  expect(container.querySelector("[data-decision-panel]")?.textContent).toContain("Measure it first.");
});

describe("where a value comes from", () => {
  const checked = answer({ ...admit, launch: { ...launch, preset: { id: "p1", name: "Long context", fields: ["host"] } } });
  const card = configCard({ ...cfg, preset_id: "p1" });

  it("is said once the newest answer is for what the card shows", async () => {
    await renderCard({ card, queue: queueOf(checked) });
    expect(hostSource()).toBe("preset “Long context”");
  });

  it("waits while the next check is under way", async () => {
    await renderCard({ card, queue: queueOf(checked, true) });
    expect(hostSource()).toBe("not yet checked");
  });

  it("waits while the answer is for older paths, Settings or files", async () => {
    await renderCard({ card, queue: queueOf({ ...checked, revision: "r0" }) });
    expect(hostSource()).toBe("not yet checked");
  });

  it("waits while a field's value is invalid", async () => {
    await renderCard({ card, queue: queueOf(checked) });
    await type(PORT_FIELD_ID, "99999");
    expect(hostSource()).toBe("not yet checked");
  });
});

describe("Start and the saves", () => {
  const enabled = () => [buttonNamed("Start server")!, buttonNamed("Save as new…")!].map((b) => !b.disabled);

  it("wait on an invalid value", async () => {
    await renderCard();
    expect(enabled()).toEqual([true, true]);
    await type(PORT_FIELD_ID, "99999");
    expect(enabled()).toEqual([false, false]);
    await type(PORT_FIELD_ID, "8080");
    expect(enabled()).toEqual([true, true]);
  });

  it("wait while the paths are being changed", async () => {
    await renderCard();
    await act(async () => useAppStore.setState({ pathsBusy: true }));
    expect(enabled()).toEqual([false, false]);
  });

  it("wait on the network access question", async () => {
    vi.spyOn(api, "startServer").mockResolvedValue({ status: "confirm_nonloopback" } as never);
    await renderCard({ card: configCard({ ...cfg, host: "0.0.0.0" }) });
    await press("Start server");
    expect(container.querySelector('[data-notice="bind"]')).not.toBeNull();
    expect(enabled()).toEqual([false, false]);
  });

  it("need a model", async () => {
    await renderCard({ card: configCard({ ...cfg, model_path: "" }) });
    expect(enabled()).toEqual([false, false]);
  });
});

describe("the card's state", () => {
  const applied: AppliedProposal[] = [{ extension_id: "example.policy", option: "--ctx-size", values: ["4096"], reason: "", replaces: [], field: "ctx_size" }];
  const tight: RowView = { kind: "tight", text: "Reduced.", context: 4096, rechecking: true, pending: true, checkedAt: 7 };

  it("keeps nothing of the last answer but the check under way while an edit waits", () => {
    expect(cardGate(tight, true, true)).toEqual({
      view: { kind: "checking", text: "", context: null, rechecking: false, pending: true, checkedAt: null }, canStart: false,
    });
  });

  it("is a refusal for now's headline, with no time of its own", () => {
    expect(withGiveUp(tight, true, giveUpOf(forNow, 1, "k"))).toEqual({
      view: { kind: "checking", text: "Still reading the model.", context: 4096, rechecking: false, pending: true, checkedAt: null }, canStart: false,
    });
  });

  it("is a Start's refusal at the time it came, with no context and the check under way", () => {
    // The refusal of a build that sends the applied proposals with it.
    const decision: LaunchCheck = { ...refused("Needs more memory."), applied };
    expect(withStartRefusal(tight, true, { key: "k", decision, after: 1, at: 9, fromStart: true }, { checksLaunches: true, revision: "r1", now: 10 })).toEqual({
      view: { kind: "doesnt_fit", text: "Needs more memory.", context: null, rechecking: false, pending: true, checkedAt: 9 }, canStart: false,
    });
  });
});

describe("the restart preview", () => {
  const SAME = "A restart would start the same launch as the running server.";
  const checked = answer({ ...admit, launch });
  const missing = answer(admit);
  /** Fit check also holds an earlier Start's refusal, so its picker lists every panel there is. */
  async function panels(server: ServerState, props: Partial<CardProps>) {
    await act(async () => useAppStore.setState({ server }));
    await keepStartRefusal(refused("Needs more memory."), cfg, 0);
    await renderCard({ ...props, tab: "fit" });
    return panelNames();
  }

  it("is listed for a launch that is the same as the running one, and says so", async () => {
    expect(await panels({ ...ready, launch }, { queue: queueOf(checked) })).toEqual([LAST_START_REFUSED, RESTART_CONTEXT]);
    await act(async () => useAppStore.setState({ startOutcome: useAppStore.getInitialState().startOutcome }));
    expect(text()).toContain(SAME);
  });

  it("is not listed without the running server's launch record", async () => {
    expect(await panels(ready, { queue: queueOf(checked) })).toEqual([]);
  });

  it("is not listed without the check's launch record", async () => {
    expect(await panels({ ...ready, launch }, { queue: queueOf(missing) })).toEqual([]);
  });

  it("is not listed without a check", async () => {
    expect(await panels({ ...ready, launch }, { queue: queueOf(null) })).toEqual([]);
  });

  // Not a state ion reports, as a stopped server carries no launch record: the preview is for ion's
  // own running server alone, whatever record is left.
  it("is not listed while the sign-in server is the one to switch from, even beside a launch record", async () => {
    const signIn = { endpoint: "127.0.0.1:8080", preset_id: "p0", since: "7" };
    expect(await panels({ ...ready, phase: "stopped", launch }, { queue: queueOf(checked), signIn })).toEqual([]);
    expect(buttonNamed("Switch to this")).toBeDefined();
  });

  it("is not listed with no server to switch from, even beside a launch record", async () => {
    expect(await panels({ ...ready, phase: "stopped", launch }, { queue: queueOf(checked) })).toEqual([]);
    expect(buttonNamed("Start server")).toBeDefined();
  });
});

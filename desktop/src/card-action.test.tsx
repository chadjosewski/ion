// @vitest-environment jsdom
// A refusal's action on the top card. Its Settings patch is written first, with only the extension
// ids it changes and its fields' markers, and the store is told Settings changed; only then does
// the form take the action's values. A failed write, or a configuration that changed while it ran, leaves
// the form alone. A Settings field another writer changed asks which value to keep, and the
// question belongs to the row and the configuration it was met on.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, events, type DecisionAction, type LaunchCheck, type ServerConfig, type Settings } from "./api/tauri";
import { TopCardContainer } from "./components/home/TopCard";
import type { CheckQueue } from "./lib/checkQueue";
import type { TopCard } from "./lib/homeModel";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const cfg: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 8192, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const configCard = (config: ServerConfig = cfg, rowId = "setup:p1"): TopCard => ({ kind: "config", rowId, config, label: "Selected", setupName: "Long context" });
const apply: DecisionAction = { label: "Use 4,096 tokens", patch: [{ field: "ctx_size", value: 4096 }, { field: "settings/ctx_size", value: 4096 }] };
const refusal = (actions: DecisionAction[] = [apply]): LaunchCheck => ({ outcome: "refuse", transient: false, blocks_save: false, headline: "Needs more memory.", findings: [], actions, working: [] });

function stubQueue(check: LaunchCheck): CheckQueue {
  return {
    setConfigs() {}, setRevision() {}, revision: () => "r1", recheck() {}, hold() {}, idle: async () => {},
    answer: (id) => (id === "top" ? { check, error: null, revision: "r1", transientSince: null, checkedAt: 1 } : null),
    pending: () => false, subscribe: () => () => {}, stop() {},
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

// "opaque.a" has no control here; its integer was rounded when Settings were read, so writing
// it back would change the file.
const stored = (patch: Partial<Settings> = {}): Settings => ({
  default_host: "127.0.0.1", default_port: 8080, ctx_size: 8192, revision: "r0",
  extensions: JSON.parse('{"opaque.a":{"big":12345678901234567890,"ratio":0.1},"edit.b":{"mode":"fast","level":1}}'), ...patch,
} as Settings);
const conflictError = { error: { code: "conflict", retryable: true, message: "Settings changed elsewhere.", details: {
  kind: "settings_conflict", revision: "r1", current: { ctx_size: 9000, revision: "r1" }, base_known: true,
  conflicts: [{ field: "ctx_size", base: 8192, theirs: 9000, yours: 4096 }],
} } };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();
let configs: ServerConfig[];

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  configs = [];
  shownProps = null;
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

const wait = (ms: number) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
const flush = () => wait(0);
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const ctxSize = () => container.querySelector<HTMLInputElement>("#ctx_size")?.value ?? null;
const conflictShown = () => (container.textContent ?? "").includes("another window or program changed");
const errorNotice = () => container.querySelector('[data-notice="error"]')?.textContent ?? null;

type CardProps = Parameters<typeof TopCardContainer>[0];
let shownProps: CardProps | null;
/** Renders the top card, its check refusing with an action; again with other props is Home passing them. */
async function renderCard(extra: Partial<CardProps> = {}) {
  const base: CardProps = shownProps ?? {
    card: configCard(), queue: stubQueue(refusal()), signIn: null, signInConfig: null, tab: "fit",
    onConfigChange: (config) => configs.push(config), onSaved() {}, onClearSelection() {}, onServersChanged() {},
  };
  const props: CardProps = { ...base, ...extra };
  shownProps = props;
  await act(async () => root.render(<TopCardContainer {...props} />));
  await flush();
}
/** The form's context size, as the Basics tab shows it, then back to Fit check. */
async function formCtx() {
  await renderCard({ tab: "basics" });
  const value = ctxSize();
  await renderCard({ tab: "fit" });
  return value;
}
async function press(label: string) {
  await act(async () => buttonNamed(label)!.click());
  await flush();
  await flush();
}

describe("a refusal's action", () => {

  it("writes its Settings patch, tells the store Settings changed, then the form takes its values", async () => {
    vi.spyOn(api, "getSettings").mockResolvedValue(stored());
    const write = deferred<Settings>();
    const update = vi.spyOn(api, "updateSettings").mockReturnValue(write.promise);
    await renderCard();
    const revision = useAppStore.getState().settingsRevision;
    await press("Use 4,096 tokens");
    expect(update).toHaveBeenCalledTimes(1);
    const [sent, markers] = update.mock.calls[0];
    expect(sent.ctx_size).toBe(4096);
    expect(sent.extensions).toEqual({});
    expect(markers).toEqual(["ctx_size"]);
    // While the write runs, the form is as it was.
    expect(useAppStore.getState().serverBusy).toBe(true);
    expect(await formCtx()).toBe("8192");
    await act(async () => write.resolve(stored({ ctx_size: 4096 })));
    await flush();
    expect(useAppStore.getState().settingsRevision).toBe(revision + 1);
    expect(useAppStore.getState().serverBusy).toBe(false);
    expect(await formCtx()).toBe("4096");
    await wait(450);
    expect(configs.map((c) => c.ctx_size)).toEqual([4096]);
  });

  const cases: [DecisionAction["patch"], object, string[], number][] = [
    [[{ field: "settings/ctx_size", value: 4096 }], {}, ["ctx_size"], 4096],
    [[{ field: "settings/extensions/edit.b/mode", value: "slow" }], { "edit.b": { mode: "slow", level: 1 } }, ["extensions/edit.b/mode"], 8192],
  ];
  for (const [patch, sent, markers, ctx] of cases) {
    it(`sends only the extension ids ${patch[0].field} changes, with its fields' markers`, async () => {
      vi.spyOn(api, "getSettings").mockResolvedValue(stored());
      const update = vi.spyOn(api, "updateSettings").mockImplementation(async (value) => value);
      await renderCard({ queue: stubQueue(refusal([{ label: "Apply", patch }])) });
      await press("Apply");
      expect(update).toHaveBeenCalledTimes(1);
      const [value, dropMarkers] = update.mock.calls[0];
      expect({ ...value.extensions }).toEqual(sent);
      expect(value.ctx_size).toBe(ctx);
      expect(dropMarkers).toEqual(markers);
    });
  }

  it("leaves the form alone when the Settings write fails", async () => {
    vi.spyOn(api, "getSettings").mockResolvedValue(stored());
    vi.spyOn(api, "updateSettings").mockRejectedValue(new Error("write failed"));
    await renderCard();
    const revision = useAppStore.getState().settingsRevision;
    await press("Use 4,096 tokens");
    expect(errorNotice()).toContain("write failed");
    expect(useAppStore.getState().serverBusy).toBe(false);
    expect(useAppStore.getState().settingsRevision).toBe(revision);
    expect(await formCtx()).toBe("8192");
    await wait(450);
    expect(configs).toEqual([]);
  });

  it("leaves another row's form alone when it is shown before the write ends", async () => {
    vi.spyOn(api, "getSettings").mockResolvedValue(stored());
    const write = deferred<Settings>();
    vi.spyOn(api, "updateSettings").mockReturnValue(write.promise);
    await renderCard();
    await press("Use 4,096 tokens");
    await renderCard({ card: configCard({ ...cfg, ctx_size: 2048 }, "setup:p2") });
    await act(async () => write.resolve(stored({ ctx_size: 4096 })));
    await flush();
    expect(await formCtx()).toBe("2048");
    await wait(450);
    expect(configs).toEqual([]);
  });
});

describe("a Settings conflict of an action", () => {

  /** Presses the action, whose first write meets another writer's change to ctx_size. */
  async function conflicted() {
    let reads = 0;
    vi.spyOn(api, "getSettings").mockImplementation(async () => (reads++ === 0 ? stored() : stored({ ctx_size: 9000, revision: "r1" })));
    const update = vi.spyOn(api, "updateSettings").mockRejectedValueOnce(conflictError).mockImplementation(async (value) => value);
    await renderCard();
    await press("Use 4,096 tokens");
    return update;
  }

  for (const choice of ["Use mine", "Keep theirs"] as const) {
    it(`asks which ctx_size to keep, applies none of the action until asked, and ${choice} applies it`, async () => {
      const update = await conflicted();
      expect(conflictShown()).toBe(true);
      expect(errorNotice()).toBeNull();
      expect(await formCtx()).toBe("8192");
      // A choice made as the paths go busy waits, and the question stays.
      await act(async () => {
        useAppStore.setState({ pathsBusy: true });
        buttonNamed(choice)!.click();
      });
      await flush();
      await act(async () => useAppStore.setState({ pathsBusy: false }));
      await flush();
      expect(conflictShown()).toBe(true);
      expect(update).toHaveBeenCalledTimes(1);
      await press(choice);
      expect(conflictShown()).toBe(false);
      if (choice === "Use mine") {
        expect(update).toHaveBeenCalledTimes(2);
        expect(update.mock.calls[1][0].ctx_size).toBe(4096);
        expect(update.mock.calls[1][0].revision).toBe("r1");
      } else {
        expect(update).toHaveBeenCalledTimes(1);
      }
      expect(await formCtx()).toBe("4096");
      expect(useAppStore.getState().serverBusy).toBe(false);
    });
  }

  it("drops the question on another row, even one with the same configuration", async () => {
    await conflicted();
    expect(conflictShown()).toBe(true);
    await renderCard({ card: configCard(cfg, "setup:p2") });
    expect(conflictShown()).toBe(false);
    await renderCard({ card: configCard(cfg, "setup:p1") });
    expect(conflictShown()).toBe(false);
  });

  it("drops the question once the row's configuration changes", async () => {
    await conflicted();
    expect(conflictShown()).toBe(true);
    await renderCard({ card: configCard({ ...cfg, ctx_size: 2048 }) });
    expect(conflictShown()).toBe(false);
  });
});

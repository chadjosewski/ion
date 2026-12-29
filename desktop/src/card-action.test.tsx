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
function typeInto(value: string) {
  const input = container.querySelector<HTMLInputElement>("#ctx_size")!;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}
const typeCtx = (value: string) => act(async () => typeInto(value));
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

  it("leaves the form alone when the row's own configuration changed before the write ends", async () => {
    vi.spyOn(api, "getSettings").mockResolvedValue(stored());
    const write = deferred<Settings>();
    vi.spyOn(api, "updateSettings").mockReturnValue(write.promise);
    await renderCard();
    await press("Use 4,096 tokens");
    await renderCard({ card: configCard({ ...cfg, port: 9090 }) });
    await act(async () => write.resolve(stored({ ctx_size: 4096 })));
    await flush();
    expect(await formCtx()).toBe("8192");
    await wait(450);
    expect(configs).toEqual([]);
  });

  it("keeps an edit made after the click, before the card is drawn busy", async () => {
    vi.spyOn(api, "getSettings").mockResolvedValue(stored());
    const write = deferred<Settings>();
    vi.spyOn(api, "updateSettings").mockReturnValue(write.promise);
    // Basics was open before Fit check, so its fields are there to type into.
    await renderCard({ tab: "basics" });
    await renderCard({ tab: "fit" });
    await act(async () => {
      buttonNamed("Use 4,096 tokens")!.click();
      typeInto("2048");
    });
    await flush();
    await act(async () => write.resolve(stored({ ctx_size: 4096 })));
    await flush();
    expect(await formCtx()).toBe("2048");
    await wait(450);
    expect(configs.map((c) => c.ctx_size)).toEqual([2048]);
  });

  const pathChanges: [string, Partial<ReturnType<typeof useAppStore.getState>>][] = [
    ["are being changed", { pathsBusy: true }], ["were changed", { pathsRevision: 7 }],
  ];
  for (const [when, change] of pathChanges) {
    it(`leaves the form alone when the paths ${when} as the write ends`, async () => {
      vi.spyOn(api, "getSettings").mockResolvedValue(stored());
      const write = deferred<Settings>();
      vi.spyOn(api, "updateSettings").mockReturnValue(write.promise);
      await renderCard();
      const revision = useAppStore.getState().settingsRevision;
      await press("Use 4,096 tokens");
      await act(async () => useAppStore.setState(change));
      await act(async () => write.resolve(stored({ ctx_size: 4096 })));
      await flush();
      // Settings were written all the same, and the store knows.
      expect(useAppStore.getState().settingsRevision).toBe(revision + 1);
      expect(await formCtx()).toBe("8192");
      await wait(450);
      expect(configs).toEqual([]);
    });
  }

  it("changes only the form when it patches no Settings", async () => {
    const read = vi.spyOn(api, "getSettings").mockResolvedValue(stored());
    const update = vi.spyOn(api, "updateSettings").mockImplementation(async (value) => value);
    await renderCard({ queue: stubQueue(refusal([{ label: "Here only", patch: [{ field: "ctx_size", value: 4096 }] }])) });
    const revision = useAppStore.getState().settingsRevision;
    await press("Here only");
    expect(read).not.toHaveBeenCalled();
    expect(await formCtx()).toBe("4096");
    expect(update).not.toHaveBeenCalled();
    expect(useAppStore.getState().settingsRevision).toBe(revision);
  });

  for (const busy of ["serverBusy", "pathsBusy"] as const) {
    it(`does nothing when clicked as ${busy} is set, and applies once clicked again after it`, async () => {
      const read = vi.spyOn(api, "getSettings").mockResolvedValue(stored());
      const update = vi.spyOn(api, "updateSettings").mockImplementation(async (value) => value);
      await renderCard();
      // Clicked before the card is drawn again, so the button is not disabled yet.
      await act(async () => {
        useAppStore.setState({ [busy]: true });
        buttonNamed("Use 4,096 tokens")!.click();
      });
      await flush();
      expect(useAppStore.getState()[busy]).toBe(true);
      expect(read).not.toHaveBeenCalled();
      await act(async () => useAppStore.setState({ [busy]: false }));
      expect(await formCtx()).toBe("8192");
      await press("Use 4,096 tokens");
      expect(update).toHaveBeenCalledTimes(1);
      expect(await formCtx()).toBe("4096");
    });
  }

  it("says that it could not be applied when the failure has no text, and drops that once pressed again", async () => {
    vi.spyOn(api, "getSettings").mockResolvedValue(stored());
    const again = deferred<Settings>();
    vi.spyOn(api, "updateSettings").mockRejectedValueOnce({}).mockReturnValue(again.promise);
    await renderCard();
    await press("Use 4,096 tokens");
    expect(errorNotice()).toContain("ion could not apply this change.");
    await press("Use 4,096 tokens");
    expect(useAppStore.getState().serverBusy).toBe(true);
    expect(errorNotice()).toBeNull();
    await act(async () => again.resolve(stored({ ctx_size: 4096 })));
    await flush();
    expect(await formCtx()).toBe("4096");
  });

  it("writes nothing when Settings cannot be read", async () => {
    vi.spyOn(api, "getSettings").mockRejectedValue(new Error("read failed"));
    const update = vi.spyOn(api, "updateSettings").mockImplementation(async (value) => value);
    await renderCard();
    await press("Use 4,096 tokens");
    expect(errorNotice()).toContain("read failed");
    expect(update).not.toHaveBeenCalled();
    expect(useAppStore.getState().serverBusy).toBe(false);
    expect(await formCtx()).toBe("8192");
  });

  it("shows a late failure on the row it was pressed on, not on the row chosen meanwhile", async () => {
    vi.spyOn(api, "getSettings").mockResolvedValue(stored());
    const write = deferred<Settings>();
    vi.spyOn(api, "updateSettings").mockReturnValue(write.promise);
    await renderCard();
    await press("Use 4,096 tokens");
    await renderCard({ card: configCard(cfg, "setup:p2") });
    await act(async () => write.reject(new Error("write failed")));
    await flush();
    expect(errorNotice()).toBeNull();
    await renderCard({ card: configCard(cfg, "setup:p1") });
    expect(errorNotice()).toContain("write failed");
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

  it("keeps the question when a choice is clicked as the server goes busy", async () => {
    const update = await conflicted();
    await act(async () => {
      useAppStore.setState({ serverBusy: true });
      buttonNamed("Use mine")!.click();
    });
    await flush();
    await act(async () => useAppStore.setState({ serverBusy: false }));
    await flush();
    expect(conflictShown()).toBe(true);
    expect(update).toHaveBeenCalledTimes(1);
  });

  // Both fields the action sets in Settings were changed elsewhere.
  const both: DecisionAction = { label: "Apply both", patch: [
    { field: "ctx_size", value: 4096 }, { field: "settings/ctx_size", value: 4096 }, { field: "settings/extensions/edit.b/mode", value: "slow" },
  ] };
  const bothConflict = { error: { ...conflictError.error, details: { ...conflictError.error.details, conflicts: [
    ...conflictError.error.details.conflicts, { field: "extension", extension_id: "edit.b", base: { mode: "fast" }, theirs: { mode: "eco" }, yours: { mode: "slow" } },
  ] } } };
  type Choice = "Use mine" | "Keep theirs";
  /** The choice `label` of the question about `field`: on the notice line, or in the list of notices
   *  below it, whose picker is moved to it. */
  async function choiceFor(field: string, label: Choice) {
    const id = `settings-conflict-${field}`;
    const shown = () => [...container.querySelectorAll<HTMLButtonElement>(`[data-notice-actions="${id}"] button, [data-notice-detail="${id}"] button`)].find((b) => b.textContent === label);
    const values = [...container.querySelectorAll<HTMLOptionElement>('select[aria-label="Notice shown"] option')].map((o) => o.value);
    for (const value of values) {
      if (shown()) break;
      await act(async () => {
        const picker = container.querySelector<HTMLSelectElement>('select[aria-label="Notice shown"]')!;
        picker.value = value;
        picker.dispatchEvent(new Event("change", { bubbles: true }));
      });
    }
    return shown();
  }
  async function choose(field: string, label: Choice) {
    const button = await choiceFor(field, label);
    await act(async () => button!.click());
    await flush();
    await flush();
  }
  const orders: [string, Choice, string, Choice][] = [
    ["ctx_size", "Keep theirs", "extension:edit.b", "Use mine"], ["extension:edit.b", "Use mine", "ctx_size", "Keep theirs"],
    ["ctx_size", "Use mine", "extension:edit.b", "Keep theirs"], ["extension:edit.b", "Keep theirs", "ctx_size", "Use mine"],
    ["ctx_size", "Keep theirs", "extension:edit.b", "Keep theirs"],
  ];
  for (const [first, choice, second, other] of orders) {
    it(`asks for each of two fields, and writes only those to keep as mine: ${choice} for ${first}, then ${other} for ${second}`, async () => {
      let reads = 0;
      vi.spyOn(api, "getSettings").mockImplementation(async () => (reads++ === 0 ? stored() : stored({ ctx_size: 9000, revision: "r1", extensions: { "edit.b": { mode: "eco", level: 1 } } })));
      const update = vi.spyOn(api, "updateSettings").mockRejectedValueOnce(bothConflict).mockImplementation(async (value) => value);
      await renderCard({ queue: stubQueue(refusal([both])) });
      await press("Apply both");
      expect(await choiceFor(second, other)).toBeDefined();
      await choose(first, choice);
      // The first field is settled; the other is still asked about, and nothing is applied.
      expect(await choiceFor(first, choice)).toBeUndefined();
      expect(await choiceFor(second, other)).toBeDefined();
      expect(update).toHaveBeenCalledTimes(1);
      expect(await formCtx()).toBe("8192");
      await choose(second, other);
      expect(conflictShown()).toBe(false);
      const mine = [[first, choice], [second, other]].filter(([, c]) => c === "Use mine").map(([field]) => field);
      expect(update).toHaveBeenCalledTimes(1 + mine.length);
      if (mine.length > 0) {
        const [sent, markers] = update.mock.calls[1];
        expect(sent.ctx_size).toBe(mine[0] === "ctx_size" ? 4096 : 9000);
        expect(sent.extensions).toEqual(mine[0] === "ctx_size" ? {} : { "edit.b": { mode: "slow", level: 1 } });
        expect(markers).toEqual(mine[0] === "ctx_size" ? ["ctx_size"] : ["extensions/edit.b/mode"]);
      }
      // The action's own values reach the form whatever was kept in Settings.
      expect(await formCtx()).toBe("4096");
    });
  }

  it("asks again when Settings changed once more before Use mine was written", async () => {
    vi.spyOn(api, "getSettings").mockResolvedValue(stored());
    const details = conflictError.error.details;
    const second = { error: { ...conflictError.error, details: { ...details, conflicts: [{ ...details.conflicts[0], theirs: 9500 }] } } };
    const update = vi.spyOn(api, "updateSettings").mockRejectedValueOnce(conflictError).mockRejectedValueOnce(second);
    await renderCard();
    await press("Use 4,096 tokens");
    expect(container.textContent).toContain("Theirs: 9000; yours: 4096.");
    await press("Use mine");
    expect(container.textContent).toContain("Theirs: 9500; yours: 4096.");
    expect(await formCtx()).toBe("8192");
    await press("Keep theirs");
    expect(conflictShown()).toBe(false);
    expect(update).toHaveBeenCalledTimes(2);
    expect(await formCtx()).toBe("4096");
  });

  it("drops the question once another action is pressed", async () => {
    vi.spyOn(api, "getSettings").mockResolvedValue(stored());
    const write = deferred<Settings>();
    vi.spyOn(api, "updateSettings").mockRejectedValueOnce(conflictError).mockReturnValue(write.promise);
    await renderCard({ queue: stubQueue(refusal([apply, { label: "Use 2,048 tokens", patch: [{ field: "settings/ctx_size", value: 2048 }] }])) });
    await press("Use 4,096 tokens");
    expect(conflictShown()).toBe(true);
    await press("Use 2,048 tokens");
    expect(conflictShown()).toBe(false);
    await act(async () => write.reject(new Error("write failed")));
    await flush();
    expect(conflictShown()).toBe(false);
    expect(errorNotice()).toContain("write failed");
  });

  it("drops the question at an edit of the form, and typing the value back does not bring it back", async () => {
    await conflicted();
    await renderCard({ tab: "basics" });
    expect(conflictShown()).toBe(true);
    await typeCtx("2048");
    expect(conflictShown()).toBe(false);
    await typeCtx("8192");
    expect(conflictShown()).toBe(false);
    // The question leaves no error behind.
    expect(errorNotice()).toBeNull();
  });

  it("is not asked on a card that has no configuration, and nothing is written there", async () => {
    vi.spyOn(api, "getSettings").mockResolvedValue(stored());
    const write = deferred<Settings>();
    const update = vi.spyOn(api, "updateSettings").mockReturnValueOnce(write.promise).mockImplementation(async (value) => value);
    await renderCard();
    await press("Use 4,096 tokens");
    // A server ion does not manage is shown by the time the write is refused.
    await renderCard({ card: { kind: "running", owner: "external", rowId: null } });
    await act(async () => write.reject(conflictError));
    await flush();
    expect(buttonNamed("Use mine")).toBeUndefined();
    await renderCard({ card: configCard() });
    expect(buttonNamed("Use mine")).toBeUndefined();
    expect(errorNotice()).toContain("Nothing was changed: another window or program changed Context size in Settings.");
    expect(update).toHaveBeenCalledTimes(1);
    expect(useAppStore.getState().serverBusy).toBe(false);
  });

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

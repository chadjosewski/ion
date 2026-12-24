// @vitest-environment jsdom
// The server panel's draft and its network access question. An Options edit shows at once, reaches
// Home and its check only once the typing has paused, and goes with its row; Start waits for the
// edited configuration's own answer and launches that configuration. A Start on an address other
// machines can reach asks first, and the question holds only for the configuration it was asked
// for: nothing is started as confirmed without a click on it.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type LaunchCheck, type LocalModel, type Preset, type ServerConfig } from "./api/tauri";
import { PORT_FIELD_ID, TopCardContainer } from "./components/home/TopCard";
import type { CheckQueue } from "./lib/checkQueue";
import type { TopCard } from "./lib/homeModel";
import { CHECK_DELAY_MS } from "./lib/launchCheck";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];
const CODING = "setup:p1";
const LAN = "setup:p2";
const MODEL_B = "model:/m/b.gguf";
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const lan: Preset = { id: "p2", name: "lan", model_path: "/m/a.gguf", host: "0.0.0.0", port: 8080, ctx_size: 16384, created_at: 2 };
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [], applied: [] } as unknown as LaunchCheck;
const loopback = (host: string) => host === "127.0.0.1";

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let start: MockInstance<typeof api.startServer>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [coding, lan], default_id: null, last_used: null });
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockResolvedValue(admit);
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "readAutostartLog").mockResolvedValue([]);
  vi.spyOn(api, "clearServerLog").mockResolvedValue(undefined as never);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  // The backend's own rule: an address other machines can reach needs a confirmed Start.
  start = vi.spyOn(api, "startServer").mockImplementation(async (config, confirmed) =>
    (loopback(config.host) || confirmed ? { status: "started" } : { status: "confirm_nonloopback" }) as never);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  vi.useRealTimers();
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.restoreAllMocks();
});

/** Lets `ms` of fake time pass, and the promises and renders it lets run. */
const pass = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const settle = () => pass(CHECK_DELAY_MS + 50);
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const press = async (button: HTMLButtonElement | null | undefined) => {
  expect(button).toBeTruthy();
  expect(button!.disabled).toBe(false);
  await act(async () => { button!.click(); });
  await pass(0);
};
const field = (id: string) => container.querySelector<HTMLInputElement>(`#${id}`)!;
/** One input event. */
function input(id: string, value: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field(id), value);
  field(id).dispatchEvent(new Event("input", { bubbles: true }));
}
const type = (id: string, value: string) => act(async () => { input(id, value); });
const notice = (id: string) => container.querySelector<HTMLElement>(`[data-notice="${id}"]`);
const noticeButton = (id: string, label: string) => [...container.querySelectorAll<HTMLButtonElement>(`[data-notice-actions="${id}"] button`)].find((b) => b.textContent === label);
const selectedId = () => container.querySelector('button[aria-pressed="true"]')?.closest("[data-row-id]")?.getAttribute("data-row-id") ?? null;
const choose = (id: string) => press(container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`));
/** Each Start asked of the backend: its address, and whether it was sent as confirmed. */
const starts = () => start.mock.calls.map(([config, confirmed]) => [`${config.host}:${config.port}`, confirmed === true]);
/** The context sizes checked for launch, each time one was. */
const checkedSizes = () => vi.mocked(api.checkLaunch).mock.calls.map(([config]) => config.ctx_size ?? null);

async function renderHome(row: string) {
  await act(async () => root.render(<Home />));
  await pass(0);
  await pass(0);
  await choose(row);
  await settle();
  expect(selectedId()).toBe(row);
}

/** A queue that has admitted the card's configuration. */
const queue: CheckQueue = {
  setConfigs() {}, setRevision() {}, revision: () => "r1", recheck() {}, hold() {}, idle: async () => {},
  answer: (id) => (id === "top" ? { check: admit, error: null, revision: "r1", transientSince: null, checkedAt: 1 } : null),
  pending: () => false, subscribe: () => () => {}, stop() {},
};
const cfg: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const configCard = (config: ServerConfig = cfg, rowId = CODING): TopCard => ({ kind: "config", rowId, config, label: "Selected", setupName: "coding-32k" });
type CardProps = Parameters<typeof TopCardContainer>[0];
/** Renders the panel by itself; rendering it again with other props is Home passing it other ones. */
async function renderCard(extra: Partial<CardProps> = {}) {
  const props: CardProps = {
    card: configCard(), queue, signIn: null, signInConfig: null, tab: "basics",
    onConfigChange() {}, onSaved() {}, onClearSelection() {}, onServersChanged() {}, ...extra,
  };
  await act(async () => root.render(<TopCardContainer {...props} />));
  await pass(0);
}

describe("the network access question", () => {
  async function askToStart() {
    await renderHome(LAN);
    await press(buttonNamed("Start server"));
    expect(notice("bind")?.textContent).toContain("0.0.0.0:8080");
    expect(buttonNamed("Start server")!.disabled).toBe(true);
    expect(starts()).toEqual([["0.0.0.0:8080", false]]);
  }

  it("starts the server only once it is confirmed, with the configuration it was asked for", async () => {
    await askToStart();
    await press(buttonNamed("Confirm start"));
    expect(starts()).toEqual([["0.0.0.0:8080", false], ["0.0.0.0:8080", true]]);
    expect(notice("bind")).toBeNull();
  });

  it("goes for good on a port edit, and the edited address is asked about on its own", async () => {
    await askToStart();
    await type(PORT_FIELD_ID, "9090");
    expect(notice("bind")).toBeNull();
    // The port it was asked for, typed back: the question does not come back with it.
    await type(PORT_FIELD_ID, "8080");
    expect(notice("bind")).toBeNull();
    await settle();
    expect(notice("bind")).toBeNull();

    await type(PORT_FIELD_ID, "9090");
    await settle();
    await press(buttonNamed("Start server"));
    expect(notice("bind")?.textContent).toContain("0.0.0.0:9090");
    expect(starts()).toEqual([["0.0.0.0:8080", false], ["0.0.0.0:9090", false]]);
    await press(buttonNamed("Confirm start"));
    expect(starts().slice(2)).toEqual([["0.0.0.0:9090", true]]);
  });

  it("goes for good once a change of the paths is under way", async () => {
    await askToStart();
    await act(async () => useAppStore.setState({ pathsBusy: true }));
    expect(notice("bind")).toBeNull();
    await act(async () => useAppStore.setState({ pathsBusy: false }));
    await settle();
    expect(selectedId()).toBe(LAN);
    expect(notice("bind")).toBeNull();
    expect(starts()).toEqual([["0.0.0.0:8080", false]]);
  });

  it("goes once the paths have changed", async () => {
    await renderCard({ card: configCard({ ...cfg, host: "0.0.0.0" }) });
    await press(buttonNamed("Start server"));
    expect(notice("bind")).not.toBeNull();
    await act(async () => useAppStore.setState({ pathsRevision: useAppStore.getState().pathsRevision + 1 }));
    expect(notice("bind")).toBeNull();
  });

  it("is not asked while a field holds an invalid value, and is again once the value is the one it was asked for", async () => {
    await askToStart();
    await type(PORT_FIELD_ID, "");
    expect(notice("bind")).toBeNull();
    expect(notice("invalid")).not.toBeNull();
    expect(buttonNamed("Confirm start")).toBeUndefined();
    await type(PORT_FIELD_ID, "8080");
    expect(notice("bind")?.textContent).toContain("0.0.0.0:8080");
    expect(starts()).toEqual([["0.0.0.0:8080", false]]);
  });

  it("holds + Download until Cancel, which starts nothing", async () => {
    await renderHome(LAN);
    const waits = () => buttonNamed("+ Download")!.getAttribute("aria-disabled") === "true";
    expect(waits()).toBe(false);
    await press(buttonNamed("Start server"));
    expect(waits()).toBe(true);
    await press(noticeButton("bind", "Cancel"));
    expect(notice("bind")).toBeNull();
    expect(waits()).toBe(false);
    expect(starts()).toEqual([["0.0.0.0:8080", false]]);
  });

  it("is told to the panel's owner as it comes and goes, and as over when the panel unmounts under it", async () => {
    const first = vi.fn();
    const onAsking = vi.fn();
    const card = configCard({ ...cfg, host: "0.0.0.0" });
    await renderCard({ card, onAsking: first });
    expect(first.mock.calls).toEqual([[false]]);
    // The owner's newest handler is the one told.
    await renderCard({ card, onAsking });
    await press(buttonNamed("Start server"));
    expect(onAsking.mock.calls).toEqual([[true]]);
    await press(noticeButton("bind", "Cancel"));
    expect(onAsking.mock.calls).toEqual([[true], [false]]);
    await press(buttonNamed("Start server"));
    expect(onAsking.mock.calls).toEqual([[true], [false], [true]]);
    await act(async () => root.render(null));
    expect(onAsking.mock.calls).toEqual([[true], [false], [true], [false]]);
    expect(first).toHaveBeenCalledTimes(1);
  });

  describe("once it is answered", () => {
    const card = configCard({ ...cfg, host: "0.0.0.0" });
    const refused = { status: "refused", decision: { ...admit, outcome: "refuse", headline: "Not enough memory." } } as never;
    /** Save to "coding-32k", its unconfirmed try answered with the question and the confirmed one with `answer`. */
    async function confirmSave(answer: Awaited<ReturnType<typeof api.updatePreset>>) {
      const update = vi.spyOn(api, "updatePreset").mockImplementation(async (_id, _name, _model, _host, _port, _options, confirmed) =>
        (confirmed ? answer : { status: "confirm_nonloopback" }));
      await renderCard({ card, saved: { ...cfg, host: "0.0.0.0", ctx_size: 4096 } });
      await press(buttonNamed('Save to "coding-32k"'));
      expect(notice("bind")).not.toBeNull();
      expect(update.mock.calls.map((call) => call[6])).toEqual([false]);
      await press(buttonNamed("Confirm save"));
      expect(update.mock.calls.map((call) => [call[0], call[3], call[6]])).toEqual([["p1", "0.0.0.0", false], ["p1", "0.0.0.0", true]]);
      expect(start).not.toHaveBeenCalled();
    }

    it("goes with a save that was made", async () => {
      await confirmSave({ ...coding, host: "0.0.0.0" });
      expect(notice("bind")).toBeNull();
    });

    it("goes with a new preset that was made, which is sent as confirmed only then", async () => {
      const create = vi.spyOn(api, "createPreset").mockImplementation(async (_name, _model, _host, _port, _options, confirmed) =>
        (confirmed ? { ...coding, id: "p9", host: "0.0.0.0" } : { status: "confirm_nonloopback" }));
      const sent = () => create.mock.calls.map((call) => [call[0], call[2], call[5]]);
      await renderCard({ card });
      await press(buttonNamed("Save as new…"));
      await act(async () => {
        const name = container.querySelector<HTMLInputElement>('input[aria-label="Preset name"]')!;
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(name, "open");
        name.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await press(buttonNamed("Save"));
      expect(notice("bind")).not.toBeNull();
      expect(sent()).toEqual([["open", "0.0.0.0", false]]);
      await press(buttonNamed("Confirm save"));
      expect(sent()).toEqual([["open", "0.0.0.0", false], ["open", "0.0.0.0", true]]);
      expect(notice("bind")).toBeNull();
      expect(start).not.toHaveBeenCalled();
    });

    it("goes with a save that was refused", async () => {
      await confirmSave(refused);
      expect(notice("save-refused")).not.toBeNull();
      expect(notice("bind")).toBeNull();
    });

    it("goes with a Start that was made", async () => {
      await renderCard({ card });
      await press(buttonNamed("Start server"));
      await press(buttonNamed("Confirm start"));
      expect(starts()).toEqual([["0.0.0.0:8080", false], ["0.0.0.0:8080", true]]);
      expect(notice("bind")).toBeNull();
    });

    it("goes with a Start that was refused", async () => {
      await renderCard({ card });
      await press(buttonNamed("Start server"));
      expect(notice("bind")).not.toBeNull();
      start.mockResolvedValue(refused);
      await press(buttonNamed("Confirm start"));
      expect(starts()).toEqual([["0.0.0.0:8080", false], ["0.0.0.0:8080", true]]);
      expect(useAppStore.getState().startOutcome.refusal).not.toBeNull();
      expect(notice("bind")).toBeNull();
    });
  });

  describe("of Start the previous configuration", () => {
    const before: ServerConfig = { ...cfg, model_path: "/m/b.gguf", host: "0.0.0.0", port: 9000 };
    async function askForPrevious() {
      useAppStore.setState({ startOutcome: { rowId: CODING, error: null, refusal: null, previous: { config: before, presetId: "p7", decision: null } } });
      await renderCard();
      await press(buttonNamed("Start the previous configuration"));
      expect(notice("bind")?.textContent).toContain("0.0.0.0:9000");
      expect(start.mock.calls).toEqual([[before, false, "p7"]]);
    }

    it("starts the previous configuration, not the panel's, once it is confirmed", async () => {
      await askForPrevious();
      await press(buttonNamed("Confirm start"));
      expect(start.mock.calls).toEqual([[before, false, "p7"], [before, true, "p7"]]);
      expect(notice("bind")).toBeNull();
    });

    it("goes when the confirmed Start of it was refused", async () => {
      await askForPrevious();
      start.mockResolvedValue({ status: "refused", decision: { ...admit, outcome: "refuse", headline: "Not enough memory." } } as never);
      await press(buttonNamed("Confirm start"));
      expect(start).toHaveBeenCalledTimes(2);
      expect(useAppStore.getState().startOutcome.previous?.decision?.headline).toBe("Not enough memory.");
      expect(notice("bind")).toBeNull();
    });

    it("stays while a field of the panel is invalid, as it is not about the panel's values", async () => {
      await askForPrevious();
      await type("ctx_size", "-5");
      expect(field("ctx_size").getAttribute("aria-invalid")).toBe("true");
      expect(notice("bind")?.textContent).toContain("0.0.0.0:9000");
    });

    it("goes once another configuration is the one offered, or none is", async () => {
      await askForPrevious();
      const offer = (config: ServerConfig | null) => act(async () => useAppStore.getState().patchStartOutcome({ previous: config && { config, presetId: null, decision: null } }));
      await offer({ ...before, port: 9001 });
      expect(notice("bind")).toBeNull();
      await offer(before);
      expect(notice("bind")).not.toBeNull();
      await offer(null);
      expect(notice("bind")).toBeNull();
      expect(starts()).toEqual([["0.0.0.0:9000", false]]);
    });
  });
});

describe("an Options edit", () => {
  it("is checked once the typing has paused, then enables Start, which starts the edited configuration", async () => {
    await renderHome(CODING);
    const answers: ((check: LaunchCheck) => void)[] = [];
    vi.mocked(api.checkLaunch).mockClear();
    vi.mocked(api.checkLaunch).mockImplementation((config) =>
      (config.ctx_size === 4096 ? new Promise((resolve) => { answers.push(resolve); }) : Promise.resolve(admit)));
    expect(buttonNamed("Start server")!.disabled).toBe(false);

    await type("ctx_size", "4096");
    expect(buttonNamed("Checking…")!.disabled).toBe(true);
    await pass(CHECK_DELAY_MS - 1);
    expect(checkedSizes()).toEqual([]);
    expect(buttonNamed("Checking…")!.disabled).toBe(true);
    await pass(1);
    expect(checkedSizes()).toEqual([4096]);
    expect(buttonNamed("Checking…")!.disabled).toBe(true);

    await act(async () => { answers[0](admit); });
    await pass(0);
    expect(checkedSizes()).toEqual([4096]);
    await press(buttonNamed("Start server"));
    expect(start).toHaveBeenCalledTimes(1);
    const [config, confirmed, presetId] = start.mock.calls[0];
    expect(config).toMatchObject({ model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 4096 });
    expect([confirmed, presetId]).toEqual([false, "p1"]);
  });

  it("is checked once, with the last values, when more edits follow quickly", async () => {
    await renderHome(CODING);
    vi.mocked(api.checkLaunch).mockClear();
    for (const size of ["1024", "2048", "4096"]) {
      await type("ctx_size", size);
      await pass(CHECK_DELAY_MS - 100);
    }
    expect(checkedSizes()).toEqual([]);
    await pass(100);
    expect(checkedSizes()).toEqual([4096]);
    await pass(2000);
    expect(checkedSizes()).toEqual([4096]);
  });

  it("adds to another made before the panel rendered again", async () => {
    const onConfigChange = vi.fn();
    // React renders nothing until the click's handler ends, so both edits meet the same render.
    const both = () => { input("ctx_size", "4096"); input(PORT_FIELD_ID, "9090"); };
    await act(async () => root.render(
      <>
        <button type="button" onClick={both}>Both</button>
        <TopCardContainer card={configCard()} queue={queue} signIn={null} signInConfig={null} tab="basics"
          onConfigChange={onConfigChange} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />
      </>,
    ));
    await press(buttonNamed("Both"));
    await settle();
    expect(onConfigChange.mock.calls).toEqual([[{ ...cfg, ctx_size: 4096, port: 9090 }]]);
  });

  it("goes with Discard to another row, unchecked, and is not there on either row", async () => {
    await renderHome(CODING);
    vi.mocked(api.checkLaunch).mockClear();
    await type("ctx_size", "4096");
    await choose(MODEL_B);
    expect(notice("unsaved")).not.toBeNull();
    await press(noticeButton("unsaved", "Discard"));
    expect(selectedId()).toBe(MODEL_B);
    expect(field("ctx_size").value).toBe("");
    await settle();
    expect(field("ctx_size").value).toBe("");
    expect(checkedSizes()).not.toContain(4096);
    await choose(CODING);
    await settle();
    expect(field("ctx_size").value).toBe("32768");
    expect(container.querySelector("[data-unsaved-count]")).toBeNull();
    expect(checkedSizes()).not.toContain(4096);
  });

  it("never reaches the row shown when its delay ends, if the row changed without a question", async () => {
    const onConfigChange = vi.fn();
    await renderCard({ onConfigChange });
    await type("ctx_size", "4096");
    // Another preset with the same values: only the row tells them apart.
    await renderCard({ onConfigChange, card: configCard(cfg, LAN) });
    expect(field("ctx_size").value).toBe("");
    await settle();
    expect(onConfigChange).not.toHaveBeenCalled();
    // The first row again: the draft is gone, not only hidden.
    await renderCard({ onConfigChange });
    expect(field("ctx_size").value).toBe("");
    await settle();
    expect(onConfigChange).not.toHaveBeenCalled();
  });

  it("goes with Discard when the panel stays on the running server's row", async () => {
    const card: TopCard = { kind: "running", owner: "managed", rowId: CODING, config: cfg, setupName: "coding-32k" };
    useAppStore.setState({ server: { id: 1, phase: "ready", config: cfg, pid: 1, stop_error: null } });
    const onConfigChange = vi.fn();
    const onProceed = vi.fn();
    const leaving = { onProceed, onCancel() {}, onEditsSaved() {} };
    await renderCard({ card, onConfigChange });
    await type("ctx_size", "4096");
    await renderCard({ card, onConfigChange, leaving });
    await press(noticeButton("unsaved", "Discard"));
    expect(onProceed).toHaveBeenCalledTimes(1);
    expect(field("ctx_size").value).toBe("");
    expect(notice("unsaved")).toBeNull();
    await settle();
    expect(field("ctx_size").value).toBe("");
    expect(onConfigChange).not.toHaveBeenCalled();
  });

  it("is not passed on once the panel is gone", async () => {
    const onConfigChange = vi.fn();
    await renderCard({ onConfigChange });
    await type("ctx_size", "4096");
    await act(async () => root.render(null));
    await settle();
    expect(onConfigChange).not.toHaveBeenCalled();
  });

  it("goes when the paths change, unchecked, and is not there when its row is chosen again", async () => {
    await renderHome(CODING);
    vi.mocked(api.checkLaunch).mockClear();
    await type("ctx_size", "4096");
    await act(async () => { useAppStore.getState().invalidatePathData(); });
    await settle();
    expect(selectedId()).not.toBe(CODING);
    expect(checkedSizes()).not.toContain(4096);
    await choose(CODING);
    await settle();
    expect(field("ctx_size").value).toBe("32768");
    expect(container.querySelector("[data-unsaved-count]")).toBeNull();
    expect(checkedSizes()).not.toContain(4096);
  });

  it("made while the one before it is on its way to Home and back stays", async () => {
    const onConfigChange = vi.fn();
    await renderCard({ onConfigChange });
    await type("ctx_size", "4096");
    await settle();
    expect(onConfigChange.mock.calls).toEqual([[{ ...cfg, ctx_size: 4096 }]]);
    await type("ctx_size", "8192");
    await renderCard({ onConfigChange, card: configCard({ ...cfg, ctx_size: 4096 }) });
    expect(field("ctx_size").value).toBe("8192");
    await settle();
    expect(onConfigChange.mock.calls.slice(1)).toEqual([[{ ...cfg, ctx_size: 8192 }]]);
  });

  it("gives way to another configuration of its row", async () => {
    await renderCard();
    await type("ctx_size", "4096");
    await renderCard({ card: configCard({ ...cfg, ctx_size: 2048 }) });
    expect(field("ctx_size").value).toBe("2048");
    // The configuration it was made from again: the draft is gone, not only hidden.
    await renderCard();
    expect(field("ctx_size").value).toBe("");
  });

  it("is told to the panel's owner as unsaved, once per change, with its row", async () => {
    const onUnsaved = vi.fn();
    await renderCard({ onUnsaved });
    expect(onUnsaved.mock.calls).toEqual([[CODING, []]]);
    await type("ctx_size", "4096");
    expect(onUnsaved.mock.calls.slice(1)).toEqual([[CODING, ["Context size"]]]);
    // Another value of the same field changes no label.
    await type("ctx_size", "8192");
    await renderCard({ onUnsaved });
    expect(onUnsaved).toHaveBeenCalledTimes(2);
    // Another row with nothing unsaved is told too, although its list is as empty as at first.
    await type("ctx_size", "");
    expect(onUnsaved.mock.calls.slice(2)).toEqual([[CODING, []]]);
    await renderCard({ onUnsaved, card: configCard({ ...cfg, model_path: "/m/b.gguf" }, MODEL_B) });
    expect(onUnsaved.mock.calls.slice(3)).toEqual([[MODEL_B, []]]);
  });
});

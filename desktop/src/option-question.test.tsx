// @vitest-environment jsdom
// The question before a server gets options with which a model or a client can act on this computer, on
// the server panel alone: Start, a switch, Start the previous configuration, Save and Set as auto-start
// default ask once, in the notice line, with network access in the same question. Nothing stops before
// the answer, and an answer covers only the question that was shown.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type LaunchCheck, type OptionsQuestion, type Preset, type ServerConfig, type ServerState } from "./api/tauri";
import { TopCardContainer } from "./components/home/TopCard";
import type { CheckQueue } from "./lib/checkQueue";
import type { TopCard } from "./lib/homeModel";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const cfg: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 8192, n_gpu_layers: null, threads: null, extra_args: "--tools read_file", extensions: {} };
const preset: Preset = { id: "p1", name: "coding", model_path: cfg.model_path, host: cfg.host, port: cfg.port, ctx_size: 8192, extra_args: cfg.extra_args, created_at: 1 };
const FIRST: TopCard = { kind: "config", rowId: "setup:p1", config: cfg, label: "Selected", setupName: "coding" };
const SECOND: TopCard = { ...FIRST, rowId: "setup:p2", setupName: "coding copy" };
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [], applied: [] } as unknown as LaunchCheck;
const tools: OptionsQuestion = {
  network: false, host: "127.0.0.1",
  options: [{ option: "--tools", value: "read_file", place: "Extra arguments of this setup", allows: "The model can read files on this computer." }],
};
const more: OptionsQuestion = {
  ...tools, network: true, host: "0.0.0.0",
  options: [...tools.options, { option: "--mcp-servers-json", value: null, place: "Extra arguments in Settings", allows: "Starts the programs its JSON names." }],
};
const asks = (question: OptionsQuestion) => ({ status: "confirm_options" as const, ...question });
const own: ServerState = { id: 3, phase: "ready", pid: 42, stop_error: null, config: { ...cfg, model_path: "/m/b.gguf" } };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
type CardProps = Parameters<typeof TopCardContainer>[0];
let shown: CardProps;
/** What the panel asked of the backend, in order. */
let did: string[];
/** The question the backend asks of a start or save it has no answer for, and the one a check carries. */
let question: OptionsQuestion | null;
/** The question it asked last, which `confirmed` answers. */
let askedLast: OptionsQuestion | null;
let start: MockInstance<typeof api.startServer>;
let update: MockInstance<typeof api.updatePreset>;
let setDefault: MockInstance<typeof api.setDefaultPreset>;

const queue: CheckQueue = {
  setConfigs() {}, setRevision() {}, stop() {}, subscribe: () => () => {}, hold() {}, idle: async () => {}, recheck() {},
  revision: () => "r1", pending: () => false,
  answer: (id) => (id === "top" ? { check: { ...admit, question: question ?? undefined }, error: null, revision: "r1", transientSince: null, checkedAt: 1 } : null),
};

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, presets: [preset, { ...preset, id: "p2", name: "coding copy" }], defaultPresetId: null });
  did = [];
  question = tools;
  askedLast = null;
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  start = vi.spyOn(api, "startServer").mockImplementation(async (_config, confirmed) => {
    did.push(confirmed ? "start confirmed" : "start");
    if (question === null || (confirmed && askedLast === question)) return { status: "started", server_id: 4 };
    askedLast = question;
    return asks(question);
  });
  vi.spyOn(api, "checkLaunch").mockImplementation(async () => {
    did.push("check");
    return { ...admit, question: question ?? undefined, question_answered: question !== null && askedLast === question };
  });
  vi.spyOn(api, "stopServer").mockImplementation(async () => { did.push("stop"); });
  vi.spyOn(api, "clearServerLog").mockImplementation(async () => { did.push("clear log"); });
  update = vi.spyOn(api, "updatePreset").mockImplementation(async (id, name, _m, _h, _p, _o, confirmed) => {
    did.push(confirmed ? "save confirmed" : "save");
    return confirmed ? { ...preset, id, name } : asks(tools);
  });
  setDefault = vi.spyOn(api, "setDefaultPreset").mockImplementation(async () => {
    did.push("set default");
    return did.includes("save confirmed") ? { rebound: false, note: null } : asks(tools);
  });
  shown = { card: FIRST, queue, groups: [], signIn: null, signInConfig: null, tab: "basics", onConfigChange() {}, onSaved() {}, onClearSelection() {}, onServersChanged() {} } as CardProps;
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.restoreAllMocks();
});

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
async function show(props: Partial<CardProps> = {}) {
  shown = { ...shown, ...props };
  await act(async () => root.render(<TopCardContainer {...shown} />));
  await flush();
}
const settle = async (run: () => void) => { await act(async () => run()); await flush(); };
const press = (label: string) => settle(() => {
  const found = [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
  if (!found || found.disabled) throw new Error(`${label} is ${found ? "disabled" : "not shown"}`);
  found.click();
});
const notice = (id: string) => container.querySelector(`[data-notice="${id}"]`)?.textContent ?? null;
const ASKED = "Allow --tools?\nThe model can read files on this computer: --tools read_file (Extra arguments of this setup).";

describe("a Start", () => {
  it("asks once with the options, their places and what they allow, and then starts", async () => {
    await show();
    await press("Start server");
    expect(notice("bind")).toBe(ASKED);
    // Nothing started, so the last server's log stays.
    expect(did).toEqual(["start"]);
    await press("Confirm start");
    expect(did).toEqual(["start", "clear log", "start confirmed"]);
    expect(notice("bind")).toBeNull();
    expect(start.mock.calls[1][0]).toEqual(start.mock.calls[0][0]);
  });

  it("asks about network access in the same question, and shows no value that may hold a key", async () => {
    question = more;
    await show({ card: { ...FIRST, config: { ...cfg, host: "0.0.0.0" } } });
    await press("Start server");
    expect(notice("bind")).toBe(
      "Allow --tools, --mcp-servers-json and network access?\nThe model can read files on this computer: --tools read_file (Extra arguments of this setup).\n"
      + "Starts the programs its JSON names: --mcp-servers-json (Extra arguments in Settings).\n"
      + "Network access: The server will listen on 0.0.0.0:8080. Other machines may reach this endpoint where the network permits it. Requests require the engine API key.",
    );
    await press("Confirm start");
    expect(did.filter((what) => what.startsWith("start"))).toEqual(["start", "start confirmed"]);
  });

  it("starts nothing on Cancel, and asks again on the next Start", async () => {
    await show();
    await press("Start server");
    await press("Cancel");
    expect(notice("bind")).toBeNull();
    await press("Start server");
    expect(did).toEqual(["start", "start"]);
    expect(notice("bind")).toBe(ASKED);
  });

  it("asks what the backend asks now when that is more than was confirmed", async () => {
    await show();
    await press("Start server");
    start.mockResolvedValueOnce(asks({ ...more, network: false }));
    await press("Confirm start");
    expect(notice("bind")).toContain("Allow --tools, --mcp-servers-json?");
  });

  it("says that nothing was started when the answer comes on another row", async () => {
    let answer: (value: Awaited<ReturnType<typeof api.startServer>>) => void = () => {};
    start.mockReturnValue(new Promise((resolve) => { answer = resolve; }));
    await show();
    await press("Start server");
    await show({ card: SECOND });
    await settle(() => answer(asks(tools)));
    expect(notice("bind")).toBeNull();
    expect(notice("not-started")).toBe("Not started: starting coding with --tools needs your confirmation. Select coding and start it again.");
  });
});

describe("a switch", () => {
  beforeEach(() => useAppStore.setState({ server: own }));

  it("asks before it stops the running server", async () => {
    await show();
    await press("Switch to this");
    expect(did).toEqual(["check", "start"]);
    expect(notice("bind")).toBe(ASKED);
    await press("Confirm start");
    expect(did).toEqual(["check", "start", "check", "clear log", "stop", "start confirmed"]);
  });

  it("asks before it stops anything also when the same question was cancelled before", async () => {
    await show();
    await press("Switch to this");
    await press("Cancel");
    await press("Switch to this");
    expect(did).toEqual(["check", "start", "check", "start"]);
    expect(notice("bind")).toBe(ASKED);
  });

  it("asks again before it stops anything when the options are not the confirmed ones", async () => {
    await show();
    await press("Switch to this");
    question = { ...more, network: false };
    await press("Confirm start");
    expect(did).toEqual(["check", "start", "check", "start confirmed"]);
    expect(notice("bind")).toContain("--mcp-servers-json");
    await press("Confirm start");
    expect(did.slice(4)).toEqual(["check", "clear log", "stop", "start confirmed"]);
    expect(notice("bind")).toBeNull();
  });

  /** The backend's answers to a setup with the options `own`, to which a launch policy extension adds
   *  `added`: a start says `own` first, or network access alone, and `added` only to one that is
   *  confirmed so far. While the server to replace runs, a start with nothing left to ask fails. */
  function withExtension(own: string[], added: string[], network: boolean) {
    const about = (options: string[]): OptionsQuestion => ({
      network, host: network ? "0.0.0.0" : "127.0.0.1",
      options: options.map((option) => ({ option, value: null, place: "Example", allows: "Example." })),
    });
    let last: string[] = [];
    const ask = (options: string[]) => { last = options; return asks(about(options)); };
    const all = [...own, ...added];
    start.mockImplementation(async (_config, confirmed) => {
      did.push(confirmed ? "start confirmed" : "start");
      const open = (options: string[]) => options.some((option) => !confirmed || !last.includes(option));
      if (open(own)) return ask(own);
      if (network && !confirmed) { last = []; return { status: "confirm_nonloopback" }; }
      if (open(added)) return ask(all);
      if (!did.includes("stop")) throw new Error("A server is already running.");
      return { status: "started", server_id: 4 };
    });
    vi.spyOn(api, "checkLaunch").mockImplementation(async () => {
      did.push("check");
      return { ...admit, question: about(all), question_answered: all.every((option) => last.includes(option)) };
    });
    return { ...FIRST, config: { ...cfg, host: network ? "0.0.0.0" : "127.0.0.1" } } as TopCard;
  }

  it.each([
    ["adds to the setup's own options", ["--path"], ["--media-path"], false, ["Allow --path?", "Allow --path, --media-path?"]],
    ["adds one beside network access", [], ["--media-path"], true, ["The server will listen on", "Allow --media-path and network access?"]],
    ["adds nothing", ["--path"], [], false, ["Allow --path?"]],
  ])("comes to its start when an extension %s", async (_what, own, added, network, questions) => {
    await show({ card: withExtension(own, added, network) });
    await press("Switch to this");
    for (const [i, text] of questions.entries()) {
      expect(did, `question ${i + 1}`).not.toContain("stop");
      expect(notice("bind")).toContain(text);
      await press("Confirm start");
    }
    expect(did.slice(-4)).toEqual(["check", "clear log", "stop", "start confirmed"]);
    expect(notice("bind")).toBeNull();
    expect(notice("error")).toBeNull();
  });

  it("offers the stopped server's configuration when the question comes only after the stop", async () => {
    question = null;
    start.mockResolvedValueOnce(asks(tools));
    await show();
    await press("Switch to this");
    expect(did).toEqual(["check", "clear log", "stop"]);
    expect(notice("bind")).toBe(ASKED);
    expect(useAppStore.getState().startOutcome.previous?.config).toEqual(own.config);
  });
});

it("asks before Start the previous configuration", async () => {
  await show();
  await act(async () => useAppStore.setState((s) => ({ startOutcome: { ...s.startOutcome, rowId: "setup:p1", previous: { config: own.config!, presetId: null, decision: null } } })));
  await flush();
  await press("Start the previous configuration");
  expect(notice("bind")).toBe(ASKED);
  await press("Confirm start");
  expect(start.mock.calls.map(([config, confirmed]) => [config.model_path, confirmed])).toEqual([["/m/b.gguf", false], ["/m/b.gguf", true]]);
});

describe("Set as auto-start default", () => {
  const DEFAULT = "Set as auto-start default";

  it("asks for a preset without the answer, saves it and then sets the default", async () => {
    await show();
    await press(DEFAULT);
    expect(notice("bind")).toBe(ASKED.replace("Allow --tools?", "Save a preset with --tools?"));
    expect(did).toEqual(["set default", "save"]);
    await press("Confirm save");
    expect(did).toEqual(["set default", "save", "save confirmed", "set default"]);
    expect(update.mock.calls[1].slice(0, 2)).toEqual(["p1", "coding"]);
    expect(setDefault).toHaveBeenLastCalledWith("p1");
  });

  it("saves no unsaved changes along with it", async () => {
    await show({ saved: { ...cfg, ctx_size: 4096 } });
    await press(DEFAULT);
    expect(did).toEqual(["set default"]);
    expect(notice("error")).toContain("Save or discard your changes first");
  });
});

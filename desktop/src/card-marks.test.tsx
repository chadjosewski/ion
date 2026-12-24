// @vitest-environment jsdom
// The top card marks the fields a launch decision names: a refused Start's or save's findings first,
// then the card's own check; and it shows under a blank field the value its check chose for it.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type ControlGroup, type DecisionFinding, type LaunchCheck, type LocalModel, type Preset } from "./api/tauri";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [{ name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null }];
const coding: Preset = { id: "p1", name: "coding", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, created_at: 1 };
const controls: ControlGroup[] = [{ extension_id: "example.policy", problem: null, controls: [
  { key: "level", label: "Level", help: "", kind: { type: "integer", min: 0, max: 3 }, default: 1, restart: "needs_restart", provenance: null },
] }];
const finding = (field: string, text: string): DecisionFinding => ({ field, value: null, provenance: null, limit: null, text });
const decision = (outcome: LaunchCheck["outcome"], findings: DecisionFinding[], extra: Partial<LaunchCheck> = {}): LaunchCheck => ({
  outcome, transient: false, blocks_save: false, headline: outcome === "refuse" ? "Refused." : "", findings, actions: [], working: [], ...extra,
});

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => ({ presets: [coding], default_id: null, last_used: null }));
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockResolvedValue(decision("admit", []));
  vi.spyOn(api, "listControls").mockResolvedValue(controls);
  vi.spyOn(api, "clearServerLog").mockResolvedValue(undefined as never);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, serverBusy: false, pathsBusy: false, server: previous.server });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(previous);
  vi.restoreAllMocks();
});

const wait = (ms: number) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
const flush = () => wait(0);
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const byId = (id: string) => document.getElementById(id) as HTMLInputElement | null;
const invalid = (id: string) => byId(id)?.getAttribute("aria-invalid");
const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
const tab = (name: string) => [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((b) => b.textContent?.replace(/!$/, "") === name)!;
const panel = () => container.querySelector<HTMLElement>('[role="tabpanel"]') ?? container;
async function openSetup() {
  await act(async () => root.render(<Home />));
  await flush();
  await click(rowButton("setup:p1"));
  await wait(450);
}

it("marks every field a refused check names, and says what it found about the model", async () => {
  vi.mocked(api.checkLaunch).mockResolvedValue(decision("refuse", [
    finding("model_path", "This model is not allowed here."),
    finding("host", "Host is not allowed."),
    finding("port", "Port is reserved."),
    finding("ctx_size", "Context is too large."),
    finding("extensions/example.policy/level", "Level is too high."),
  ]));
  await openSetup();
  await click(tab("Basics"));
  expect(invalid("top-card-host")).toBe("true");
  expect(invalid("top-card-port")).toBe("true");
  expect(invalid("ctx_size")).toBe("true");
  expect(invalid("n_gpu_layers")).toBe("false");
  expect(panel().textContent).toContain("This model is not allowed here.");
  expect(panel().textContent).toContain("Host is not allowed.");
  expect(panel().textContent).toContain("Port is reserved.");
  expect(panel().textContent).toContain("Context is too large.");
  // The launch policy controls sit in Fit check.
  await click(tab("Fit check"));
  expect(invalid("ext-example.policy-level")).toBe("true");
  expect(byId("ext-example.policy-level-message")?.textContent).toBe("Level is too high.");
});

it("marks only what a refused Start names, not what the card's check noted", async () => {
  vi.mocked(api.checkLaunch).mockResolvedValue(decision("admit", [finding("ctx_size", "Context is near the limit.")]));
  await openSetup();
  await click(tab("Basics"));
  expect(panel().textContent).toContain("Context is near the limit.");
  expect(invalid("ctx_size")).toBe("false");
  // The check the refusal makes the card ask again stays unanswered, so the refusal is the card's newest answer.
  vi.mocked(api.checkLaunch).mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "startServer").mockResolvedValue({ status: "refused", decision: decision("refuse", [finding("port", "Port is reserved.")]) } as never);
  await click(buttonNamed("Start server")!);
  await flush();
  await click(tab("Basics"));
  expect(invalid("top-card-port")).toBe("true");
  expect(panel().textContent).toContain("Port is reserved.");
  expect(invalid("ctx_size")).toBe("false");
  expect(panel().textContent).not.toContain("Context is near the limit.");
  expect(invalid("top-card-host")).toBe("false");
});

it("marks the MLX options' Extra arguments a refused check names", async () => {
  useAppStore.setState({ platform: { os: "macos", engine: "mlx" } });
  vi.mocked(api.checkLaunch).mockResolvedValue(decision("refuse", [finding("extra_args", "These arguments are not allowed.")]));
  await openSetup();
  await click(tab("Basics"));
  expect(panel().textContent).toContain("MLX options");
  const extra = container.querySelector<HTMLInputElement>('input[placeholder^="e.g. --max-tokens"]')!;
  expect(extra.getAttribute("aria-invalid")).toBe("true");
  expect(panel().textContent).toContain("These arguments are not allowed.");
});

it("shows under a blank field the value the card's check chose for it", async () => {
  vi.mocked(api.checkLaunch).mockResolvedValue(decision("admit", [], {
    applied: [{ extension_id: "example.policy", option: "--ctx-size", values: ["8192"], reason: "Fits this computer's memory.", replaces: [], field: "ctx_size" }],
  }));
  await openSetup();
  await click(tab("Basics"));
  expect(byId("ctx_size")?.value).toBe("");
  const hint = byId("ctx_size")!.closest("div")!.parentElement!.textContent;
  expect(hint).toContain("8192");
  expect(hint).toContain("Fits this computer's memory.");
});

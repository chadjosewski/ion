// @vitest-environment jsdom
// Home's wiring, by what it does: how it polls the sign-in task's server and drops an overtaken
// answer, the launch policy controls it lists once for the server panel and the setup badges, what
// it reads again after a Settings save, what its check queue checks after a row switch and while a
// Start is under way, the row it selects when it opens, when the log opens by itself, the focus
// recheck, Pop out, and the download status that stays in Your models while the form is open.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type ControlGroup, type LaunchCheck, type LocalModel, type Preset, type PresetStore, type SignInServer } from "./api/tauri";
import { Home, SIGN_IN_POLL_MS } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const admit: LaunchCheck = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const signedIn: SignInServer = { endpoint: "127.0.0.1:8080", preset_id: "p1", since: "7" };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  const store: PresetStore = { presets: [coding], default_id: null, last_used: null };
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => ({ ...store, presets: [...store.presets] }));
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockResolvedValue(admit);
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "readAutostartLog").mockResolvedValue([]);
  vi.spyOn(api, "clearServerLog").mockResolvedValue(undefined as never);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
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

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.trim() === label)!;
const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
const logToggle = () => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.includes("Server log"))!;
const modelsPane = () => container.querySelector<HTMLElement>('section[aria-label="Your models"]')!;
const shown = (element: Element | null) => element !== null && element.closest("[hidden]") === null;

async function renderHome() {
  await act(async () => root.render(<Home />));
  await flush();
  await flush();
}

it("waits for each sign-in answer before it asks again", async () => {
  vi.useFakeTimers();
  const answer = deferred<SignInServer | null>();
  const read = vi.mocked(api.signInServer).mockReturnValueOnce(answer.promise);
  await act(async () => root.render(<Home />));
  await act(async () => { await vi.advanceTimersByTimeAsync(3 * SIGN_IN_POLL_MS); });
  expect(read).toHaveBeenCalledTimes(1);

  // The next read is one period after the answer, not after the read began.
  await act(async () => { answer.resolve(null); });
  await act(async () => { await vi.advanceTimersByTimeAsync(SIGN_IN_POLL_MS - 1); });
  expect(read).toHaveBeenCalledTimes(1);
  await act(async () => { await vi.advanceTimersByTimeAsync(1); });
  expect(read).toHaveBeenCalledTimes(2);
});

it("drops a sign-in answer that a newer read overtook", async () => {
  const first = deferred<SignInServer | null>();
  const read = vi.mocked(api.signInServer).mockReturnValueOnce(first.promise);
  await renderHome();
  // Home shown again reads the sign-in server again; that answer (none) lands first.
  await act(async () => { useAppStore.getState().setPage("settings"); });
  await act(async () => { useAppStore.getState().setPage("home"); });
  await flush();
  expect(read).toHaveBeenCalledTimes(2);

  await act(async () => { first.resolve(signedIn); });
  await flush();
  expect(logToggle().getAttribute("aria-expanded")).toBe("false");
  expect(container.textContent).not.toContain("From the auto-start log file");
});

it("lists the launch policy controls once, for Fit check and the setup badges", async () => {
  const groups: ControlGroup[] = [{
    extension_id: "fixture-policy",
    controls: [{
      key: "mode", label: "Mode", help: "", default: "fast", restart: "next_request", provenance: null, badge: true,
      kind: { type: "choice", options: [{ value: "fast", label: "Fast" }, { value: "slow", label: "Slow" }] },
    }],
    problem: null,
  }];
  vi.mocked(api.listControls).mockResolvedValue(groups);
  await renderHome();
  expect(container.querySelector('[data-row-id="setup:p1"] [data-badge]')?.textContent).toBe("Fast");

  await click(rowButton("setup:p1"));
  await click([...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((t) => t.textContent === "Fit check")!);
  expect(shown(container.querySelector('[role="group"][aria-label="fixture-policy"]'))).toBe(true);
  expect(api.listControls).toHaveBeenCalledTimes(1);
});

it("reads the model catalog and the token state again after a Settings save", async () => {
  await renderHome();
  const [catalog, token] = [vi.mocked(api.listModelCatalog).mock.calls.length, vi.mocked(api.checkHfAuth).mock.calls.length];
  expect([catalog, token]).toEqual([1, 1]);
  await act(async () => { useAppStore.getState().bumpSettingsRevision(); });
  await flush();
  expect(api.listModelCatalog).toHaveBeenCalledTimes(catalog + 1);
  expect(api.checkHfAuth).toHaveBeenCalledTimes(token + 1);
});

it("checks only the new row's configuration after a row switch", async () => {
  await renderHome();
  const check = vi.mocked(api.checkLaunch);
  expect(check.mock.calls.map(([config]) => config.model_path)).toEqual(["/m/a.gguf"]);
  check.mockClear();
  await click(rowButton("model:/m/b.gguf"));
  await flush();
  expect(check.mock.calls.length).toBeGreaterThan(0);
  expect(check.mock.calls.map(([config]) => config.model_path).filter((path) => path !== "/m/b.gguf")).toEqual([]);
});

it("starts no check in a Home opened while a Start is under way, until the Start is over", async () => {
  useAppStore.setState({ serverBusy: true });
  await renderHome();
  expect(rowButton("model:/m/a.gguf")).not.toBeNull();
  expect(api.checkLaunch).not.toHaveBeenCalled();
  await act(async () => { useAppStore.setState({ serverBusy: false }); });
  await flush();
  expect(vi.mocked(api.checkLaunch).mock.calls.map(([config]) => config.model_path)).toEqual(["/m/a.gguf"]);
});

it("selects the row of the last Start that left something to show when Home opens", async () => {
  useAppStore.setState({ startOutcome: { rowId: "setup:p1", error: "The engine exited during start.", refusal: null, previous: null } });
  await renderHome();
  expect(rowButton("setup:p1").getAttribute("aria-pressed")).toBe("true");
  expect(rowButton("model:/m/a.gguf").getAttribute("aria-pressed")).toBe("false");
  expect(container.textContent).toContain("The engine exited during start.");
});

it("opens the log while the sign-in task's server runs, with no line logged", async () => {
  vi.mocked(api.signInServer).mockResolvedValue(signedIn);
  await renderHome();
  expect(useAppStore.getState().logs).toEqual([]);
  expect(logToggle().getAttribute("aria-expanded")).toBe("true");
});

it("checks the top card's setup problem again when the window regains focus", async () => {
  vi.mocked(api.checkLaunch).mockRejectedValue({ error: { code: "fixture", retryable: true, message: "Port 8080 is taken.", detail: "" } });
  await renderHome();
  const checks = vi.mocked(api.checkLaunch).mock.calls.length;
  expect(checks).toBe(1);
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  await flush();
  expect(api.checkLaunch).toHaveBeenCalledTimes(checks + 1);
});

it("opens the log window on Pop out", async () => {
  const open = vi.spyOn(api, "openLogWindow").mockResolvedValue(undefined);
  await renderHome();
  await click(buttonNamed("Pop out"));
  expect(open).toHaveBeenCalledOnce();
});

it("keeps the download's status in Your models while the download form is open", async () => {
  useAppStore.setState({ download: { request_id: "r1", repo_id: "owner/model", current_file: "a.gguf", file_index: 1, total_files: 1, bytes_done: 1, bytes_total: 2,
    overall_bytes_done: 1, overall_bytes_total: 2, status: "downloading", stage: "transferring" } });
  await renderHome();
  expect(shown(modelsPane().querySelector("[data-download-status]"))).toBe(true);
  await click(buttonNamed("+ Download"));
  expect(shown(container.querySelector('section[aria-label="Download a new model"]'))).toBe(true);
  expect(shown(modelsPane().querySelector("[data-download-status]"))).toBe(true);
  // The form is the server panel's: Your models holds none.
  expect(modelsPane().querySelector('section[aria-label="Download a new model"]')).toBeNull();
});

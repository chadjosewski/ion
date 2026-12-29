// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type EnvironmentInfo } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { Settings } from "./Settings";

// Unrelated IPC reads stay pending while the Settings view renders.
vi.mock("@tauri-apps/api/core", () => ({ invoke: () => new Promise(() => {}) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const paths = {
  models_dir: "/fixture/models",
  venv_path: null,
  llama_server_path: null,
  presets_path: "/fixture/presets.json",
  settings_path: "/fixture/settings.json",
};
const environment: EnvironmentInfo = { ...paths, app_version: "0.1.0", log_dir: "/fixture/logs", file_log: true };
const unavailable = "File logging is unavailable for this session.";
const unknown = "Log folder status could not be read.";
const initialStore = useAppStore.getState();
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  root = createRoot(container);
  vi.spyOn(api, "getEnvironmentInfo").mockResolvedValue(environment);
  vi.spyOn(api, "getPaths").mockResolvedValue(paths);
});

afterEach(async () => {
  await act(async () => root.unmount());
  useAppStore.setState(initialStore);
  vi.restoreAllMocks();
});

it("displays the log folder without an editing control when file logging is available", async () => {
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain("Log folder");
  expect(container.textContent).toContain("/fixture/logs");
  expect(container.textContent).not.toContain(unavailable);
  expect(Array.from(container.querySelectorAll("input")).some((input) => input.value === environment.log_dir)).toBe(false);
});

it("says the logging status is unknown, not unavailable, when the path read behind both commands fails", async () => {
  // get_paths and get_environment_info read the same paths, so a malformed
  // paths file fails both while logging itself may be working.
  const failure = { error: { code: "fixture", retryable: true, message: "Could not read editable paths." } };
  vi.mocked(api.getPaths).mockRejectedValue(failure);
  vi.mocked(api.getEnvironmentInfo).mockRejectedValue(failure);
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain("Paths could not be loaded.");
  expect(container.textContent).toContain(unknown);
  expect(container.textContent).not.toContain("Log folder unavailable.");
  expect(container.textContent).not.toContain(unavailable);
});

it("reports that the log folder is unavailable when the backend returns an empty path", async () => {
  vi.mocked(api.getEnvironmentInfo).mockResolvedValue({ ...environment, log_dir: "", file_log: false });
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain("Log folder unavailable.");
  expect(container.textContent).toContain(unavailable);
});

it("shows loading while the environment read is pending", async () => {
  let resolveEnvironment!: (value: typeof environment) => void;
  vi.mocked(api.getEnvironmentInfo).mockReturnValue(new Promise((resolve) => { resolveEnvironment = resolve; }));
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain("Loading log folder…");
  expect(container.textContent).not.toContain("Log folder unavailable.");
  expect(container.textContent).not.toContain(unavailable);

  await act(async () => { resolveEnvironment(environment); });
  expect(container.textContent).toContain("/fixture/logs");
  expect(container.textContent).not.toContain("Loading log folder…");
});

it("keeps the formatted Settings error when the environment read fails", async () => {
  vi.mocked(api.getEnvironmentInfo).mockRejectedValue({
    error: { code: "fixture", retryable: true, message: "Could not read the environment.", detail: "diagnostic only" },
  });
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain("Could not read the environment.");
  expect(container.textContent).not.toContain("diagnostic only");
  expect(container.textContent).toContain(unknown);
  expect(container.textContent).not.toContain("Log folder unavailable.");
  expect(container.textContent).not.toContain("Loading log folder…");
  expect(container.textContent).not.toContain(unavailable);
});

it("retains the session log status during a path save and a rejected refresh", async () => {
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  let rejectRefresh!: (reason: unknown) => void;
  const refresh = new Promise<EnvironmentInfo>((_, reject) => { rejectRefresh = reject; });
  vi.mocked(api.getEnvironmentInfo)
    .mockResolvedValueOnce({ ...environment, file_log: false, llama_server_path: "/fixture/old-engine" })
    .mockReturnValueOnce(refresh)
    .mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "updatePaths").mockResolvedValue({
    status: "saved",
    paths: { ...paths, models_dir: "/fixture/new-models" },
  });
  vi.spyOn(api, "listModels").mockResolvedValue([]);
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [], default_id: null });
  await act(async () => { root.render(<Settings />); });

  vi.spyOn(api, "getSettings").mockResolvedValueOnce({
    default_host: "127.0.0.1", default_port: 8080, llama_server_path: null,
    ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, recommended_flags: false, allowed_web_pages: null, metrics: false,
  });
  expect(container.textContent).toContain("Resolved binary: /fixture/old-engine.");
  const field = container.querySelector<HTMLInputElement>("#path-models_dir")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, "/fixture/new-models");
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  const save = [...container.querySelectorAll("button")].find((button) => button.textContent === "Save paths")!;
  expect(save.disabled).toBe(false);
  await act(async () => { save.click(); });

  expect(save.textContent).toBe("Saving…");
  expect(container.textContent).toContain("Resolved binary: not found.");
  expect(container.textContent).toContain("/fixture/logs");
  expect(container.textContent).toContain(unavailable);
  expect(container.textContent).not.toContain("Log folder unavailable.");

  await act(async () => {
    rejectRefresh({ error: { code: "fixture", retryable: true, message: "Could not refresh the environment." } });
  });
  expect(container.textContent).toContain("Paths saved, but refreshing failed. environment: Could not refresh the environment.");
  expect(container.textContent).toContain("Resolved binary: not found.");
  expect(container.textContent).toContain("/fixture/logs");
  expect(container.textContent).toContain(unavailable);
});

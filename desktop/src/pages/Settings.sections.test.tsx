// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type EnvironmentInfo } from "../api/tauri";
import { QUOTING_HINT } from "../components/ExtraArgsField";
import { WEB_PAGES_HINT } from "../components/WebPagesField";
import { useAppStore } from "../store/appStore";
import { MlxOptionsFields } from "../components/MlxOptionsFields";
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
const initialStore = useAppStore.getState();
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  vi.spyOn(api, "getEnvironmentInfo").mockResolvedValue(environment);
  vi.spyOn(api, "getPaths").mockResolvedValue(paths);
  vi.spyOn(api, "getSettings").mockResolvedValue({
    default_host: "127.0.0.1", default_port: 8080, llama_server_path: null,
    ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, recommended_flags: false, allowed_web_pages: null, metrics: false,
  });
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({
    kind: "scheduledtask", installed: false, path: "ion Server (fixture)", label: "ion Server (fixture)", loaded: false,
    task_running: null, bound_preset_name: null, bound_preset_id: null, unit: null, conflict: null, file_wait_secs: 300, recovery: false, failed_exit_code: null,
  });
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(initialStore);
  vi.restoreAllMocks();
});

const tabs = () => Array.from(container.querySelectorAll<HTMLButtonElement>('[role="tablist"] [role="tab"]'));
const shown = () => Array.from(container.querySelectorAll<HTMLElement>("[data-settings-section]"))
  .filter((section) => !section.hidden).map((section) => section.dataset.settingsSection);

it("lists the sections in a vertical tablist, in order", async () => {
  await act(async () => { root.render(<Settings />); });

  const list = container.querySelector('[role="tablist"]')!;
  expect(list.getAttribute("aria-orientation")).toBe("vertical");
  expect(tabs().map((tab) => tab.textContent)).toEqual(["Server defaults", "Auto-start on login", "Paths", "Hugging Face", "Reset", "About"]);
  expect(tabs()[0].getAttribute("aria-selected")).toBe("true");
});

it("shows only Server defaults at first, and Paths once it is chosen", async () => {
  await act(async () => { root.render(<Settings />); });

  expect(shown()).toEqual(["defaults"]);
  const visibleText = () => Array.from(container.querySelectorAll<HTMLElement>("[data-settings-section]"))
    .filter((section) => !section.hidden).map((section) => section.textContent).join(" ");
  expect(visibleText()).toContain("Save defaults");
  expect(visibleText()).not.toContain("Save paths");

  const paths = tabs().find((tab) => tab.textContent === "Paths")!;
  await act(async () => { paths.click(); });
  expect(shown()).toEqual(["paths"]);
  expect(paths.getAttribute("aria-selected")).toBe("true");
  expect(visibleText()).toContain("Save paths");
  expect(visibleText()).not.toContain("Save defaults");
});

it("moves between sections with the up and down arrows", async () => {
  await act(async () => { root.render(<Settings />); });

  const list = container.querySelector<HTMLElement>('[role="tablist"]')!;
  await act(async () => { list.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true })); });
  expect(shown()).toEqual(["autostart"]);
  expect(document.activeElement?.textContent).toBe("Auto-start on login");
  await act(async () => { list.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true })); });
  await act(async () => { list.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true })); });
  expect(shown()).toEqual(["about"]);
});

it("keeps a section's draft when another section is chosen and it comes back", async () => {
  await act(async () => { root.render(<Settings />); });

  const host = container.querySelector<HTMLInputElement>("[data-settings-section='defaults'] input[type='text']")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(host, "127.0.0.2");
    host.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await act(async () => { tabs().find((tab) => tab.textContent === "Paths")!.click(); });
  await act(async () => { tabs().find((tab) => tab.textContent === "Server defaults")!.click(); });
  expect(container.querySelector<HTMLInputElement>("[data-settings-section='defaults'] input[type='text']")!.value).toBe("127.0.0.2");
});

it("keeps help paragraphs behind help buttons", async () => {
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).not.toContain("Adds flash attention");
  const help = container.querySelector<HTMLButtonElement>("button[aria-label='Help: Recommended flags']")!;
  expect(help).not.toBeNull();
  await act(async () => { help.focus(); });
  expect(document.querySelector('[role="tooltip"]')?.textContent).toContain("Adds flash attention");
  expect(container.querySelector("button[aria-label='Help: Auto-start on login']")).not.toBeNull();
  expect(container.querySelector("button[aria-label='Help: Hugging Face']")).not.toBeNull();
});

it("holds a long extra-arguments problem and a resplit to their lines in Server defaults, the whole text kept", async () => {
  const problem = "have an unclosed quote after --chat-template-kwargs; close it. ".repeat(6).trim();
  vi.spyOn(api, "getSettings").mockResolvedValue({
    default_host: "127.0.0.1", default_port: 8080, llama_server_path: null,
    ctx_size: null, n_gpu_layers: null, threads: null, extra_args: "--alias 'a b", recommended_flags: false, allowed_web_pages: null, metrics: false,
  });
  const check = vi.spyOn(api, "checkExtraArgs").mockResolvedValue({ problem, resplit: null });
  await act(async () => { root.render(<Settings />); });
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 600)); });

  const defaults = container.querySelector<HTMLElement>('[data-settings-section="defaults"]')!;
  const held = Array.from(defaults.querySelectorAll<HTMLElement>("[data-full-text]"));
  expect(held.some((text) => text.title === `These arguments ${problem}`)).toBe(true);

  // A saved value Start now splits otherwise: the warning, both splits in it, held to its lines.
  check.mockResolvedValue({ problem: null, resplit: { now: ["--alias", "a b"], before: ["--alias", "'a", "b"] } });
  await act(async () => { root.unmount(); });
  root = createRoot(container);
  await act(async () => { root.render(<Settings />); });
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 600)); });
  const block = container.querySelector<HTMLElement>('[data-settings-section="defaults"] [data-field-block]')!;
  expect(block).not.toBeNull();
  const warning = block.querySelector<HTMLElement>("[data-full-text]")!;
  expect(warning.title).toBe("Start reads this saved value differently now. It passes: [--alias] [a b] "
    + "Split at whitespace alone, as ion used to, they were: [--alias] ['a] [b] Edit them if the old words are what you meant. " + QUOTING_HINT);
  // The quoting hint stands in the warning, not on a line of its own.
  expect(Array.from(container.querySelectorAll<HTMLElement>('[data-settings-section="defaults"] [data-full-text]')).some((text) => text.title === QUOTING_HINT)).toBe(false);
});

it.each(["llamacpp", "mlx"] as const)("saves the allowed web pages, and says why it cannot (%s)", async (engine) => {
  useAppStore.setState({ platform: { os: engine === "mlx" ? "macos" : "windows", engine } });
  const settings = {
    default_host: "127.0.0.1", default_port: 8080, llama_server_path: null, ctx_size: null, n_gpu_layers: null, threads: null,
    extra_args: null, recommended_flags: false, allowed_web_pages: "http://a.example", metrics: false, revision: "r0",
  };
  vi.spyOn(api, "getSettings").mockResolvedValue(settings);
  const problem = "Address 1 does not start with http:// or https://.";
  const note = "Some engines take only one address.";
  vi.spyOn(api, "checkWebPages").mockImplementation(async (value) => ({
    problem: value.startsWith("http") ? null : problem, note: value.includes(" ") ? note : null,
  }));
  const save = vi.spyOn(api, "updateSettings").mockImplementation(async (sent) => sent);
  await act(async () => { root.render(<Settings />); });

  const input = container.querySelector<HTMLInputElement>("#allowed-web-pages")!;
  expect(container.querySelector("label[for='allowed-web-pages']")?.textContent).toBe("Allowed web pages");
  expect(input.value).toBe("http://a.example");
  const saveButton = () => Array.from(container.querySelectorAll("button")).find((button) => button.textContent === "Save defaults")!;
  const type = (value: string) => act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  const said = () => input.getAttribute("aria-describedby")!.split(" ").map((id) => document.getElementById(id)?.textContent);
  expect(said()).toEqual([WEB_PAGES_HINT]);

  await type("localhost:3000");
  expect(said()).toEqual([WEB_PAGES_HINT, problem]);
  expect(input.getAttribute("aria-invalid")).toBe("true");
  expect(saveButton().disabled).toBe(true);

  // A note takes the hint's line, so the page grows by none, and the value still saves.
  await type("http://localhost:3000 http://b.example");
  expect(said()).toEqual([note]);
  expect(input.getAttribute("aria-invalid")).toBe("false");
  expect(saveButton().disabled).toBe(false);

  // A check that fails says so; the save checks again, so it is not held up.
  vi.mocked(api.checkWebPages).mockRejectedValueOnce({ error: { code: "internal", message: "The check failed.", retryable: false } });
  await type("http://localhost:30");
  expect(said()).toEqual(["Not checked: The check failed."]);
  expect(input.getAttribute("aria-invalid")).toBe("false");
  expect(saveButton().disabled).toBe(false);

  await type("http://localhost:3000");
  expect(said()).toEqual([WEB_PAGES_HINT]);
  expect(saveButton().disabled).toBe(false);
  await act(async () => { saveButton().click(); });
  expect(save.mock.calls[0][0].allowed_web_pages).toBe("http://localhost:3000");

  // Emptied, no other page is allowed.
  await type("");
  await act(async () => { saveButton().click(); });
  expect(save.mock.calls[1][0].allowed_web_pages).toBeNull();
});

it("saves the usage figures switch, which only llama-server has", async () => {
  const settings = {
    default_host: "127.0.0.1", default_port: 8080, llama_server_path: null, ctx_size: null, n_gpu_layers: null, threads: null,
    extra_args: null, recommended_flags: false, allowed_web_pages: null, metrics: false, revision: "r0",
  };
  vi.spyOn(api, "getSettings").mockResolvedValue(settings);
  const save = vi.spyOn(api, "updateSettings").mockImplementation(async (sent) => sent);
  const find = () => container.querySelector<HTMLButtonElement>('button[role="switch"][aria-label="Usage figures"]');
  useAppStore.setState({ platform: { os: "macos", engine: "mlx" } });
  await act(async () => { root.render(<Settings />); });
  expect(find()).toBeNull();

  await act(async () => { useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } }); });
  const toggle = find()!;
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  // What it is for and what reading it needs stand beside it, not only in its help.
  const hint = document.getElementById(toggle.getAttribute("aria-describedby")!)!.textContent;
  expect(hint).toContain("monitoring");
  expect(hint).toContain("API key");
  await act(async () => { toggle.click(); });
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  await act(async () => { Array.from(container.querySelectorAll("button")).find((button) => button.textContent === "Save defaults")!.click(); });
  expect(save.mock.calls[0][0]).toMatchObject({ metrics: true, recommended_flags: false });
});

it("holds an MLX saved value's resplit warning to its lines in Server defaults", async () => {
  useAppStore.setState({ platform: { os: "macos", engine: "mlx" } });
  vi.spyOn(api, "getSettings").mockResolvedValue({
    default_host: "127.0.0.1", default_port: 8080, llama_server_path: null,
    ctx_size: null, n_gpu_layers: null, threads: null, extra_args: "--alias 'a b", recommended_flags: false, allowed_web_pages: null, metrics: false,
  });
  vi.spyOn(api, "checkExtraArgs").mockResolvedValue({ problem: null, resplit: { now: ["--alias", "a b"], before: ["--alias", "'a", "b"] } });
  await act(async () => { root.render(<Settings />); });
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 600)); });

  const block = container.querySelector<HTMLElement>('[data-settings-section="defaults"] [data-field-block]')!;
  expect(block).not.toBeNull();
  expect(block.querySelector<HTMLElement>("[data-full-text]")?.title).toContain("[--alias] [a b]");
});

it("says beside Extra arguments what the options ion asks about mean, on the label's line, and keeps the hint", async () => {
  vi.spyOn(api, "getSettings").mockResolvedValue({
    default_host: "127.0.0.1", default_port: 8080, llama_server_path: null,
    ctx_size: null, n_gpu_layers: null, threads: null, extra_args: "--tools all --path /srv", recommended_flags: false, allowed_web_pages: null, metrics: false,
  });
  const check = vi.spyOn(api, "checkExtraArgs").mockResolvedValue({ problem: null, resplit: null, allows: ["--tools", "--path"] });
  const defaults = async () => {
    await act(async () => { root.render(<Settings />); });
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 600)); });
    return container.querySelector<HTMLElement>('[data-settings-section="defaults"]')!;
  };
  const labelLine = (section: HTMLElement) =>
    Array.from(section.querySelectorAll("label")).find((l) => l.textContent === "Extra arguments")!.parentElement!.textContent;
  const hint = (section: HTMLElement) =>
    Array.from(section.querySelectorAll<HTMLElement>("[data-full-text]")).filter((text) => text.title.startsWith("Split like a shell")).length;
  let shown = await defaults();
  expect(labelLine(shown)).toBe("Extra arguments--tools, --path let models or clients act on this computer, for every setup. "
    + "ion asks once for each setup, and starts none at sign-in without that answer.");
  expect(hint(shown)).toBe(1);

  check.mockResolvedValue({ problem: null, resplit: null });
  await act(async () => { root.unmount(); });
  root = createRoot(container);
  shown = await defaults();
  expect(labelLine(shown)).toBe("Extra arguments");
});

it("says it in MLX's defaults too, and not beside a setup's own arguments", async () => {
  vi.spyOn(api, "checkExtraArgs").mockResolvedValue({ problem: null, resplit: null, allows: ["--trust-remote-code"] });
  for (const defaults of [true, false]) {
    await act(async () => { root.render(<MlxOptionsFields key={String(defaults)} options={{ extra_args: "--trust-remote-code" }} onChange={() => {}} onValidity={() => {}} defaults={defaults} />); });
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
    expect(container.textContent!.includes("--trust-remote-code lets models or clients act on this computer, for every setup."), String(defaults)).toBe(defaults);
  }
});

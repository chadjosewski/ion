// @vitest-environment jsdom
// Deleting the preset auto-start starts asks a second question in the server panel: what auto-start
// does instead. Nothing is sent until the user answers it, and one gesture never answers both.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type AutostartQuestion, type LocalModel, type Preset, type PresetStore } from "./api/tauri";
import { CONFIRM_DELAY_MS } from "./components/home/TopCard";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [{ name: "a.gguf", path: "/m/a.gguf", size_bytes: 1024 ** 3, context_length: null }];
const preset = (id: string, name: string): Preset => ({ id, name, model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, created_at: 1 });
const asked: AutostartQuestion = {
  review: "r1", autostart: "bound", preset_name: "Alpha", running: false, reason: null,
  presets: [{ id: "c", name: "Gamma" }, { id: "b", name: "Beta" }], default_id: "b", becomes_default: false,
};
const confirm = (extra: Partial<AutostartQuestion> = {}) => ({ status: "confirm_autostart" as const, ...asked, ...extra });

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let remove: MockInstance<typeof api.deletePreset>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const store: PresetStore = { presets: [preset("a", "Alpha"), preset("b", "Beta"), preset("c", "Gamma")], default_id: "b", last_used: null };
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => store);
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  remove = vi.spyOn(api, "deletePreset");
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, serverBusy: false, pathsBusy: false });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  vi.useRealTimers();
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(previous);
  vi.restoreAllMocks();
});

const flush = async () => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); }); };
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const ready = async () => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, CONFIRM_DELAY_MS + 50)); }); };
const notice = () => container.querySelector<HTMLElement>('[data-notice="delete"]')?.textContent ?? null;
const buttons = () => [...container.querySelectorAll<HTMLButtonElement>("[data-notice-actions] button")];
const button = (label: string) => buttons().find((b) => b.textContent === label)!;
const choice = () => container.querySelector<HTMLSelectElement>("[data-notice-actions] select");
const choose = async (label: string) => {
  const select = choice()!;
  await act(async () => {
    select.value = [...select.options].find((o) => o.textContent === label)!.value;
    select.dispatchEvent(new Event("change", { bubbles: true }));
  });
};
const menuDelete = async () => {
  const row = container.querySelector<HTMLElement>('[data-row-id="setup:a"]')!;
  await act(async () => { row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 4, clientY: 5 })); });
  await click([...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.firstChild?.textContent === "Delete preset")!);
};
/** Home with Alpha's own question answered by Delete. */
async function askDelete() {
  await act(async () => { root.render(<Home />); });
  await flush();
  await menuDelete();
  expect(notice()).toBe("Delete Alpha?");
  expect(remove).not.toHaveBeenCalled();
  button("Delete").focus();
  await click(button("Delete"));
  expect(remove.mock.calls).toEqual([["a", undefined]]);
  remove.mockClear();
}

it("offers the default first, and re-binds to it on Delete", async () => {
  remove.mockResolvedValueOnce(confirm()).mockResolvedValue({ status: "deleted" });
  await askDelete();
  expect(notice()).toContain("Auto-start starts Alpha at sign-in. Delete first re-binds it to Beta.");
  expect([...choice()!.options].map((o) => o.textContent)).toEqual(["Re-bind to Beta (default)", "Re-bind to Gamma", "Remove auto-start"]);
  // The click that answered the first question lands on nothing.
  expect(button("Delete").disabled).toBe(true);
  expect(document.activeElement).toBe(button("Cancel"));
  await ready();
  await click(button("Delete"));
  expect(remove.mock.calls).toEqual([["a", { review: "r1", choice: "rebind", preset_id: "b" }]]);
  expect(notice()).toBeNull();
});

it("waits for a choice when the default is the preset that goes, and says the choice becomes the default", async () => {
  remove.mockResolvedValueOnce(confirm({ default_id: null, becomes_default: true })).mockResolvedValue({ status: "deleted" });
  await askDelete();
  expect(notice()).toContain("Choose what it does instead.");
  await ready();
  expect(button("Delete").disabled).toBe(true);
  await choose("Re-bind to Gamma");
  expect(notice()).toContain("Delete first re-binds it to Gamma, which also becomes the default.");
  await click(button("Delete"));
  expect(remove.mock.calls).toEqual([["a", { review: "r1", choice: "rebind", preset_id: "c" }]]);
});

it("removes auto-start when that is chosen, and says a running server stops", async () => {
  remove.mockResolvedValueOnce(confirm({ running: true })).mockResolvedValue({ status: "deleted" });
  await askDelete();
  expect(notice()).toContain("Its server is running: stop it in Settings first.");
  await choose("Remove auto-start");
  expect(notice()).toContain("Delete first removes auto-start and stops its server, which is running.");
  await ready();
  await click(button("Delete"));
  expect(remove.mock.calls).toEqual([["a", { review: "r1", choice: "remove" }]]);
});

it("offers only removal for the last preset", async () => {
  remove.mockResolvedValueOnce(confirm({ presets: [], default_id: null })).mockResolvedValue({ status: "deleted" });
  await askDelete();
  expect(choice()).toBeNull();
  expect(buttons().map((b) => b.textContent)).toEqual(["Remove auto-start and delete", "Cancel"]);
  await ready();
  await click(button("Remove auto-start and delete"));
  expect(remove.mock.calls).toEqual([["a", { review: "r1", choice: "remove" }]]);
});

it("says when ion cannot tell what auto-start starts, and leaves it on Delete anyway", async () => {
  remove.mockResolvedValueOnce(confirm({ autostart: "unknown", preset_name: null, reason: "autostart.json is invalid.", presets: [], default_id: null }))
    .mockResolvedValue({ status: "deleted" });
  await askDelete();
  expect(notice()).toContain("ion cannot tell whether auto-start starts Alpha. autostart.json is invalid.");
  await ready();
  await click(button("Delete anyway"));
  expect(remove.mock.calls).toEqual([["a", { review: "r1", choice: "leave" }]]);
});

it("changes nothing on Cancel, nor on the row menu's Delete while the question stands", async () => {
  remove.mockResolvedValue(confirm());
  await askDelete();
  await menuDelete();
  await ready();
  expect(remove).not.toHaveBeenCalled();
  expect(choice()).not.toBeNull();
  await click(button("Cancel"));
  expect(remove).not.toHaveBeenCalled();
  expect(notice()).toBeNull();
});

it("asks again when the facts changed meanwhile", async () => {
  remove.mockResolvedValueOnce(confirm()).mockResolvedValueOnce(confirm({ review: "r2", autostart: "unbound", preset_name: null, presets: [], default_id: null }))
    .mockResolvedValue({ status: "deleted" });
  await askDelete();
  await ready();
  await click(button("Delete"));
  expect(notice()).toContain("Auto-start has changed and no longer starts Alpha.");
  // The new question's button is new too, so it waits again.
  expect(button("Delete anyway").disabled).toBe(true);
  await ready();
  await click(button("Delete anyway"));
  expect(remove.mock.calls[1]).toEqual(["a", { review: "r2", choice: "leave" }]);
});

it("shows why auto-start could not be changed", async () => {
  remove.mockResolvedValueOnce(confirm())
    .mockRejectedValue({ error: { code: "conflict", message: 'Auto-start could not be re-bound to "Beta", so "Alpha" was not deleted. The auto-start server is running.', retryable: true } });
  await askDelete();
  await ready();
  await click(button("Delete"));
  expect(container.querySelector('[role="alert"]')?.textContent).toContain('so "Alpha" was not deleted. The auto-start server is running.');
  expect(notice()).toBeNull();
});

// @vitest-environment jsdom
// Home's error banner and the status bar's error strip sit above the server panel, whose least
// height the window's floor is made of: each holds its text to a fixed number of lines, whole on
// focus, so a long error never pushes the panel under its minimum.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events } from "./api/tauri";
import { StatusBar } from "./components/StatusBar";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();
const LONG = "The models folder could not be read because ".repeat(20);

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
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

it("holds each line of the status bar's error strip to one line, focusable for the whole text", async () => {
  useAppStore.setState({ platformError: LONG });
  await act(async () => root.render(<StatusBar errors={[`Server updates may be incomplete. ${LONG}`, `Server status unavailable. ${LONG}`]} />));
  const strip = container.querySelector("header > div:last-child")!;
  const lines = [...strip.children] as HTMLElement[];
  expect(lines).toHaveLength(3);
  for (const line of lines) {
    const text = line.matches("[tabindex]") ? line : line.querySelector<HTMLElement>("[tabindex]");
    expect(text?.className).toContain("truncate");
    expect(text?.tabIndex).toBe(0);
  }
  expect(strip.textContent).toContain("ion could not detect the platform");
});

it("holds Home's error banner to two lines, focusable for the whole text", async () => {
  vi.spyOn(api, "listAllModels").mockRejectedValue(new Error(LONG));
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [], default_id: null, last_used: null });
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, serverBusy: false, pathsBusy: false });
  await act(async () => root.render(<Home />));
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
  const banner = container.querySelector<HTMLElement>('[role="alert"]')!;
  expect(banner.textContent).toContain("ion could not list the models.");
  const text = banner.querySelector<HTMLElement>("[tabindex]");
  expect(text?.className).toContain("line-clamp-2");
  expect(text?.tabIndex).toBe(0);
});

// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import App from "../src/App";
import { api } from "../src/api/tauri";
import { useAppStore } from "../src/store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(null) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock("../src/components/Sidebar", () => ({ Sidebar: () => null }));
vi.mock("../src/pages/Home", () => ({ Home: () => null }));
vi.mock("../src/pages/Doctor", () => ({ Doctor: () => null }));
vi.mock("../src/pages/Settings", () => ({ Settings: () => null }));
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

it("leaves Loading and shows recovery guidance when platform detection rejects an empty Error", async () => {
  const previous = useAppStore.getState();
  useAppStore.setState({ platform: null, platformError: null });
  vi.spyOn(api, "getPlatformInfo").mockRejectedValue(new Error());
  const container = document.createElement("div");
  const root = createRoot(container);
  try {
    await act(async () => { root.render(<App />); });
    expect(container.textContent).toContain("Herd could not detect the platform");
    expect(container.textContent).not.toContain("Loading");
  } finally {
    await act(async () => root.unmount());
    useAppStore.setState(previous);
    vi.restoreAllMocks();
  }
});

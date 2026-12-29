// @vitest-environment jsdom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { api, events, type ServerConfig } from "../src/api/tauri";
import { TopCardContainer, type ServerTab } from "../src/components/home/TopCard";
import { createCheckQueue } from "../src/lib/checkQueue";
import { useAppStore } from "../src/store/appStore";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(null) }));

it("reads the engine's options once, on the first tab that needs them, and keeps drafts across tab switches", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const capabilities = vi.spyOn(api, "getAdvancedCapabilities").mockResolvedValue({ batch_size: [], top_p: [], devices: [], tensor_split: [], main_gpu: [] });
  const details = vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({});
  const devices = vi.spyOn(api, "getEngineDevices").mockResolvedValue({ devices: [] });
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  const queue = createCheckQueue({ check: () => new Promise(() => {}) }, Date.now, "top");
  queue.setRevision("test", false);
  const config: ServerConfig = { model_path: "/model.gguf", host: "127.0.0.1", port: 8080 };
  const previousStore = useAppStore.getState();
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, serverBusy: false, pathsBusy: false });
  function Harness() {
    const [tab, setTab] = useState<ServerTab>("basics");
    return <TopCardContainer
      card={{ kind: "config", rowId: "model:/model.gguf", config, label: "Selected", setupName: null }}
      queue={queue} signIn={null} signInConfig={null} groups={[]} tab={tab} onTab={setTab}
      onConfigChange={() => {}} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />;
  }
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  const open = async (label: string) => {
    // A tab holding an invalid value shows a "!" after its label.
    const tab = [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(button => button.textContent?.replace(/!$/, "") === label)!;
    await act(async () => { tab.click(); });
  };
  try {
    await act(async () => { root.render(<Harness />); queue.setConfigs([{ id: "top", config }]); });
    // Basics needs them for Model name.
    expect(capabilities).toHaveBeenCalledTimes(1);
    expect(devices).not.toHaveBeenCalled();

    await open("Runtime");
    expect(container.querySelector("#advanced-batch_size")).not.toBeNull();
    await open("Generation");
    expect(container.querySelector("#advanced-top_p")).not.toBeNull();
    expect(capabilities).toHaveBeenCalledTimes(1);
    expect(details).toHaveBeenCalledTimes(1);

    await open("Placement");
    expect(devices).toHaveBeenCalledTimes(1);
    const split = () => container.querySelector<HTMLInputElement>("#advanced-tensor_split")!;
    await act(async () => {
      split().value = "1, x";
      split().dispatchEvent(new Event("input", { bubbles: true }));
    });
    await open("Basics");
    expect(split().closest("[hidden]")).not.toBeNull();
    // The invalid value on the hidden tab is named, and its tab marked: Start and the saves say why they wait.
    const placementTab = [...container.querySelectorAll('[role="tab"]')].find(button => button.textContent?.startsWith("Placement"))!;
    expect(placementTab.getAttribute("aria-label")).toBe("Placement (invalid value)");
    expect(placementTab.textContent).toBe("Placement!");
    expect(container.querySelector('[data-notice="invalid"]')?.textContent).toBe("Start and saving wait for a valid value: Tensor split weights (Placement)");
    await open("Placement");
    expect(split().value).toBe("1, x");
    expect(capabilities).toHaveBeenCalledTimes(1);
    expect(devices).toHaveBeenCalledTimes(1);
  } finally {
    await act(async () => { root.unmount(); queue.stop(); });
    container.remove();
    useAppStore.setState(previousStore);
    vi.restoreAllMocks();
  }
});

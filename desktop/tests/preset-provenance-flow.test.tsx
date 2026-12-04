// @vitest-environment jsdom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { expect, it, vi } from "vitest";
import { api, events, type LaunchCheck, type ServerConfig } from "../src/api/tauri";
import { TopCardContainer } from "../src/components/home/TopCard";
import { createCheckQueue } from "../src/lib/checkQueue";
import { CHECK_DELAY_MS } from "../src/lib/launchCheck";
import { useAppStore } from "../src/store/appStore";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(null) }));
vi.mock("../src/components/HerdDefaults", async importOriginal => ({
  ...await importOriginal<typeof import("../src/components/HerdDefaults")>(),
  useLaunchPolicyFeatures: () => ({ checks_launches: true }),
}));

it.each(["missing sidecar", "failed check"] as const)("updates checked preset provenance across edits and %s", async failure => {
  vi.useFakeTimers();
  vi.mocked(invoke).mockResolvedValue(null);
  vi.mocked(listen).mockResolvedValue(() => {});
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(api, "getAdvancedCapabilities").mockResolvedValue({ top_p: [] });
  vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({});
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  const pending: { config: ServerConfig; finish: (answer: LaunchCheck) => void; fail: (error: Error) => void }[] = [];
  const queue = createCheckQueue({
    check: config => new Promise<LaunchCheck>((finish, fail) => pending.push({ config, finish, fail })),
  }, Date.now, "top");
  queue.setRevision("test", false);
  const initial: ServerConfig = {
    model_path: "/model.gguf", host: "127.0.0.1", port: 8080,
    preset_id: "saved", advanced: { top_p: 0.8 },
  };
  const previousStore = useAppStore.getState();
  useAppStore.setState({
    platform: { os: "windows", engine: "llamacpp" },
    models: [{ path: initial.model_path, name: "model.gguf", size_bytes: 1, context_length: null, incomplete: null }],
    serverBusy: false, pathsBusy: false,
  });
  function Harness() {
    const [config, setConfig] = useState(initial);
    return <TopCardContainer
      card={{ kind: "config", rowId: "model:/model.gguf", config, label: "Selected", setupName: null }}
      queue={queue} signIn={null} signInConfig={null} optionsOpen groups={[]}
      onConfigChange={next => { setConfig(next); queue.setConfigs([{ id: "top", config: next }]); }}
      onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />;
  }
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  const allowed: LaunchCheck = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
  const checked = (fields: string[]): LaunchCheck => ({ ...allowed, launch: {
    engine: "llamacpp", program: "llama-server", program_source: null, args: [], env: [], config_files: [],
    preset: { id: "saved", name: "Personal", fields },
  } });
  const origin = () => {
    const input = container.querySelector<HTMLInputElement>("#advanced-top_p")!;
    const description = document.getElementById(input.getAttribute("aria-describedby")!)!;
    return [...description.parentElement!.querySelectorAll("p")]
      .find(node => node.textContent?.startsWith("Override source:"))?.textContent;
  };
  const edit = async (value: string) => {
    await act(async () => {
      const input = container.querySelector<HTMLInputElement>("#advanced-top_p")!;
      input.value = value;
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
  };
  try {
    await act(async () => { root.render(<Harness />); queue.setConfigs([{ id: "top", config: initial }]); });
    const advanced = [...container.querySelectorAll("details")].find(node => node.querySelector("summary")?.textContent === "Advanced")!;
    await act(async () => { advanced.open = true; advanced.dispatchEvent(new Event("toggle")); });
    expect(pending).toHaveLength(1);
    await act(async () => { pending[0].finish(checked(["advanced/top_p"])); });
    expect(origin()).toBe("Override source: preset “Personal”");

    await edit("0.7");
    expect(origin()).toBe("Override source: not yet checked");
    await act(async () => { await vi.advanceTimersByTimeAsync(CHECK_DELAY_MS - 1); });
    expect(pending).toHaveLength(1);
    expect(origin()).toBe("Override source: not yet checked");
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });
    expect(pending).toHaveLength(2);
    expect(pending[1].config).toMatchObject({ preset_id: "saved", advanced: { top_p: 0.7 } });
    expect(origin()).toBe("Override source: not yet checked");
    await act(async () => { pending[1].finish(checked(["host", "port"])); });
    expect(origin()).toBe("Override source: this launch");

    await edit("0.6");
    expect(origin()).toBe("Override source: not yet checked");
    await act(async () => { await vi.advanceTimersByTimeAsync(CHECK_DELAY_MS); });
    expect(pending).toHaveLength(3);
    expect(pending[2].config.preset_id).toBe("saved");
    await act(async () => {
      if (failure === "failed check") pending[2].fail(new Error("Check unavailable"));
      else pending[2].finish({ ...allowed, launch: { ...checked([]).launch!, preset: null } });
    });
    expect(origin()).toBe("Override source: unverified preset");
  } finally {
    await act(async () => { root.unmount(); queue.stop(); });
    container.remove();
    useAppStore.setState(previousStore);
    vi.restoreAllMocks();
    vi.useRealTimers();
  }
});

// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { api } from "../src/api/tauri";
import { Doctor } from "../src/pages/Doctor";
import { OpenChatButton } from "../src/components/OpenChatButton";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
afterEach(() => vi.restoreAllMocks());

const failure = { error: { code: "internal", message: "Check the configured path, then try again.", retryable: false } };

it("shows a structured Doctor failure without object coercion", async () => {
  vi.spyOn(api, "getHardwareInfo").mockRejectedValue(failure);
  vi.spyOn(api, "runDoctorChecks").mockRejectedValue(failure);
  const container = document.createElement("div");
  const root = createRoot(container);
  try {
    await act(async () => { root.render(<Doctor />); });
    expect(container.textContent).toContain(failure.error.message);
    expect(container.textContent).not.toContain("[object Object]");
  } finally { await act(async () => root.unmount()); }
});

it("shows the shared message after Open chat rejects", async () => {
  vi.spyOn(api, "openExternalUrl").mockRejectedValue(failure);
  const container = document.createElement("div");
  const root = createRoot(container);
  try {
    await act(async () => { root.render(<OpenChatButton endpoint="localhost:8080" engine="llamacpp" className="" />); });
    await act(async () => { container.querySelector("button")!.click(); });
    expect(container.querySelector('[role="alert"]')?.textContent).toContain(failure.error.message);
    expect(container.textContent).not.toContain("[object Object]");
    // Held to two lines beside the running server's buttons, whole on focus.
    expect(container.querySelector('[role="alert"] [data-full-text]')?.className).toContain("line-clamp-2");
  } finally { await act(async () => root.unmount()); }
});

it("hands Open chat's failure to the running card's notices when asked, and shows none of its own", async () => {
  vi.spyOn(api, "openExternalUrl").mockRejectedValue(failure);
  const reported: string[] = [];
  const container = document.createElement("div");
  const root = createRoot(container);
  try {
    await act(async () => { root.render(<OpenChatButton endpoint="localhost:8080" engine="llamacpp" className="" onError={(message) => reported.push(message)} />); });
    await act(async () => { container.querySelector("button")!.click(); });
    expect(reported).toHaveLength(1);
    expect(reported[0]).toContain("Could not open chat");
    expect(reported[0]).toContain(failure.error.message);
    expect(container.querySelector('[role="alert"]')).toBeNull();
  } finally { await act(async () => root.unmount()); }
});

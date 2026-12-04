// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { api } from "../src/api/tauri";
import { Doctor } from "../src/pages/Doctor";
import { OpenChatButton } from "../src/components/OpenChatButton";
import { open } from "@tauri-apps/plugin-shell";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/plugin-shell", () => ({ open: vi.fn() }));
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
  vi.mocked(open).mockRejectedValue(failure);
  const container = document.createElement("div");
  const root = createRoot(container);
  try {
    await act(async () => { root.render(<OpenChatButton endpoint="localhost:8080" engine="llamacpp" className="" />); });
    await act(async () => { container.querySelector("button")!.click(); });
    expect(container.querySelector('[role="alert"]')?.textContent).toContain(failure.error.message);
    expect(container.textContent).not.toContain("[object Object]");
  } finally { await act(async () => root.unmount()); }
});

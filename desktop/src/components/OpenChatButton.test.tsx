// @vitest-environment jsdom
// Open chat opens the browser URL of the server's endpoint, not the endpoint as it is bound.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api } from "../api/tauri";
import { OpenChatButton } from "./OpenChatButton";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  vi.restoreAllMocks();
});

for (const [endpoint, url] of [
  ["0.0.0.0:8080", "http://127.0.0.1:8080/"],
  ["[::]:9000", "http://localhost:9000/"],
  ["127.0.0.1:8080", "http://127.0.0.1:8080/"],
] as const) {
  it(`opens ${url} for a server on ${endpoint}`, async () => {
    const open = vi.spyOn(api, "openExternalUrl").mockResolvedValue(undefined);
    await act(async () => root.render(<OpenChatButton endpoint={endpoint} engine="llamacpp" className="" />));
    const button = [...container.querySelectorAll("button")].find((b) => b.textContent === "Open chat")!;
    await act(async () => { button.click(); });
    expect(open.mock.calls).toEqual([[url]]);
  });
}

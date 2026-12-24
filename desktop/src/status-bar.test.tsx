// The status bar's summary with a held answer: the outside server that answered on the port the
// poll followed before Home's configuration moved elsewhere.
import { expect, it, vi } from "vitest";
import type { ServerState, ServerStatus } from "./api/tauri";
import { statusSummary } from "./components/StatusBar";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const stopped: ServerState = { id: 3, phase: "stopped", config: null, pid: null, stop_error: null };
const starting: ServerState = {
  id: 3, phase: "starting", pid: 42, stop_error: null,
  config: { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8081 },
};
const notListening: ServerStatus = { running: false, endpoint: "127.0.0.1:8081", model_id: null, autostart: null };
const heldExternal: ServerStatus = { running: true, endpoint: "127.0.0.1:8080", model_id: "other", autostart: null };

it("names the held outside server while ion's slot is stopped and the polled port is quiet", () => {
  expect(statusSummary(stopped, notListening, false, heldExternal))
    .toEqual({ tone: "external", text: "Server stopped · External server on 127.0.0.1:8080" });
  expect(statusSummary(stopped, null, false, heldExternal))
    .toEqual({ tone: "external", text: "Server stopped · External server on 127.0.0.1:8080" });
});

it("ignores the held answer while ion's own server is not stopped", () => {
  expect(statusSummary(starting, notListening, false, heldExternal)).toEqual({ tone: "busy", text: "Starting · a.gguf" });
});

it("ignores a held answer from the auto-start server", () => {
  const autostart = { ...heldExternal, autostart: { label: "ion", preset_name: "Daily" } };
  expect(statusSummary(stopped, notListening, false, autostart)).toEqual({ tone: "stopped", text: "Server stopped · not listening" });
});

it("ignores a held answer that no longer reports a server", () => {
  expect(statusSummary(stopped, notListening, false, { ...heldExternal, running: false }))
    .toEqual({ tone: "stopped", text: "Server stopped · not listening" });
});

it("lets the polled port's own answer win over the held one", () => {
  const polled: ServerStatus = { running: true, endpoint: "127.0.0.1:8081", model_id: null, autostart: null };
  expect(statusSummary(stopped, polled, false, heldExternal)).toEqual({ tone: "external", text: "External server · 127.0.0.1:8081" });
});

it("says not listening without a held answer", () => {
  expect(statusSummary(stopped, notListening, false)).toEqual({ tone: "stopped", text: "Server stopped · not listening" });
  expect(statusSummary(stopped, notListening, false, null)).toEqual({ tone: "stopped", text: "Server stopped · not listening" });
});

// @vitest-environment jsdom
// A download runs in the backend and outlives a reload of the window. After a reload (a fresh store,
// App mounted again) the window reads get_download_state and adopts the running download: its
// progress and Cancel download come back, and Cancel targets only that download.
import { act, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App";
import {
  api,
  events,
  type DownloadErrorEvent,
  type DownloadCancelled,
  type DownloadFinished,
  type DownloadProgress,
  type DownloadSnapshot,
  type DownloadStarted,
} from "./api/tauri";
import { DownloadPanel, DownloadStatus } from "./components/DownloadPanel";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
// Home's download status and form, without the rest of Home.
vi.mock("./pages/Home", () => ({
  Home: () => (
    <>
      <DownloadStatus />
      <DownloadPanel onClose={() => {}} />
    </>
  ),
}));
vi.mock("./pages/Doctor", () => ({ Doctor: () => null }));
vi.mock("./pages/Settings", () => ({ Settings: () => null }));

const fresh = useAppStore.getInitialState();
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

type Handlers = {
  started?: (evt: DownloadStarted) => void;
  progress?: (evt: DownloadProgress) => void;
  finished?: (evt: DownloadFinished) => void;
  error?: (evt: DownloadErrorEvent) => void;
  cancelled?: (evt: DownloadCancelled) => void;
};
let on: Handlers;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  // A reloaded window: the store as it starts.
  useAppStore.setState(fresh, true);
  useAppStore.setState({
    catalog: [{ repo_id: "owner/other", display_name: "Other", size_estimate: "1 GB", description: "Another model.", quants: ["Q4_K_M"], context_length: null }],
    hfAuthed: true,
  });
  vi.spyOn(api, "getPlatformInfo").mockResolvedValue({ os: "windows", engine: "llamacpp" });
  vi.spyOn(api, "getServerState").mockResolvedValue(fresh.server);
  vi.spyOn(api, "serverLog").mockResolvedValue([]);
  vi.spyOn(api, "checkServerStatus").mockResolvedValue({ running: false, endpoint: "127.0.0.1:8080", model_id: null, autostart: null });
  on = {};
  const capture = <K extends keyof Handlers>(key: K) => (handler: NonNullable<Handlers[K]>) => {
    on[key] = handler;
    return Promise.resolve(() => {});
  };
  vi.spyOn(events, "onDownloadStarted").mockImplementation(capture("started"));
  vi.spyOn(events, "onDownloadProgress").mockImplementation(capture("progress"));
  vi.spyOn(events, "onDownloadFinished").mockImplementation(capture("finished"));
  vi.spyOn(events, "onDownloadError").mockImplementation(capture("error"));
  vi.spyOn(events, "onDownloadCancelled").mockImplementation(capture("cancelled"));
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(fresh, true);
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const MB = 1024 * 1024;
function snapshot(fields: Partial<DownloadSnapshot> = {}): DownloadSnapshot {
  return {
    request_id: "r1",
    repo_id: "owner/model",
    kind: "quant",
    stage: "transferring",
    current_file: "model-Q4_K_M.gguf",
    file_index: 1,
    total_files: 1,
    bytes_done: 40 * MB,
    bytes_total: 100 * MB,
    overall_bytes_done: 40 * MB,
    overall_bytes_total: 100 * MB,
    cancel_requested: false,
    ...fields,
  };
}
const progress = (request_id: string, done: number): DownloadProgress => ({
  request_id,
  repo_id: "owner/model",
  current_file: "model-Q4_K_M.gguf",
  file_index: 1,
  total_files: 1,
  bytes_done: done * MB,
  bytes_total: 100 * MB,
  overall_bytes_done: done * MB,
  overall_bytes_total: 100 * MB,
});
const finished = (request_id: string): DownloadFinished => ({
  request_id, repo_id: "owner/model", local_path: "/models/owner__model", already_present: false,
});

/** A promise and the function that resolves it. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

const flush = async () => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); }); };
const status = () => container.querySelector<HTMLElement>("[data-download-status]");
const button = (text: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.trim() === text);
const fire = async (send: () => void) => { await act(async () => { send(); }); };
async function mount(strict = false) {
  await act(async () => { root.render(strict ? <StrictMode><App /></StrictMode> : <App />); });
  await flush();
}

it("restores progress and Cancel download after the store is reset mid-transfer", async () => {
  const read = vi.spyOn(api, "getDownloadState").mockResolvedValue(snapshot());
  const cancel = vi.spyOn(api, "cancelDownload").mockResolvedValue(true);
  const start = vi.spyOn(api, "downloadModel");
  await mount();
  expect(read).toHaveBeenCalled();
  expect(status()?.textContent).toContain("Downloading and checking model files…");
  expect(status()?.textContent).toContain("(40%)");
  expect(status()?.textContent).toContain("owner/model");

  await fire(() => on.progress!(progress("r1", 60)));
  expect(status()?.textContent).toContain("(60%)");

  // The form shows the download as running, and Start does not ask for another.
  const busy = button("Downloading...")!;
  expect(busy.disabled).toBe(true);
  await act(async () => { busy.click(); });
  expect(start).not.toHaveBeenCalled();

  await act(async () => { button("Cancel download")!.click(); });
  await flush();
  expect(cancel.mock.calls).toEqual([["r1"]]);
  await fire(() => on.cancelled!({ request_id: "r1", repo_id: "owner/model" }));
  expect(status()?.textContent).toContain("Download cancelled.");
});

it("an adopted download's end events bring its picture file and what a cancel left out", async () => {
  vi.spyOn(api, "getDownloadState").mockResolvedValueOnce(snapshot()).mockResolvedValue(null);
  await mount();
  await fire(() => on.finished!({ ...finished("r1"), picture_file: "mmproj-F16.gguf" }));
  expect(status()?.textContent).toContain("Picture file on Basics: mmproj-F16.gguf");
  await act(async () => useAppStore.setState({ download: { ...snapshot(), request_id: "r2", status: "downloading" } }));
  await fire(() => on.cancelled!({ request_id: "r2", repo_id: "owner/model", note: "Its picture file is missing." }));
  expect(status()?.textContent).toContain("Its picture file is missing.");
});

it("a transfer that finishes while the resync is in flight stays complete", async () => {
  const answer = deferred<DownloadSnapshot | null>();
  vi.spyOn(api, "getDownloadState").mockReturnValueOnce(answer.promise).mockResolvedValue(null);
  await mount();
  // The end event overtakes the read's answer, which was taken while the download still ran.
  await fire(() => on.finished!(finished("r1")));
  await fire(() => on.progress!(progress("r1", 90)));
  await act(async () => { answer.resolve(snapshot()); });
  await flush();
  expect(status()?.textContent).toContain("Download complete.");
  expect(button("Cancel download")).toBeUndefined();
  await fire(() => on.progress!(progress("r1", 95)));
  expect(status()?.textContent).toContain("Download complete.");
  expect(button("Cancel download")).toBeUndefined();
});

it("a transfer that finished before the read leaves nothing to reopen", async () => {
  const answer = deferred<DownloadSnapshot | null>();
  vi.spyOn(api, "getDownloadState").mockReturnValueOnce(answer.promise).mockResolvedValue(null);
  await mount();
  await fire(() => on.finished!(finished("r1")));
  await act(async () => { answer.resolve(null); });
  await flush();
  expect(useAppStore.getState().download).toBeNull();
  await fire(() => on.progress!(progress("r1", 99)));
  await flush();
  expect(useAppStore.getState().download).toBeNull();
  expect(status()).toBeNull();
});

it("cancel only targets the current transfer", async () => {
  vi.useFakeTimers();
  const tick = async (ms = 0) => { await act(async () => { await vi.advanceTimersByTimeAsync(ms); }); };
  const answer = deferred<DownloadSnapshot | null>();
  const read = vi.spyOn(api, "getDownloadState").mockReturnValueOnce(answer.promise);
  const cancel = vi.spyOn(api, "cancelDownload").mockResolvedValue(false);
  await act(async () => { root.render(<App />); });
  await tick();
  // An earlier download's late events arrive during the read.
  await fire(() => on.progress!(progress("r0", 99)));
  await fire(() => on.cancelled!({ request_id: "r0", repo_id: "owner/old" }));
  await act(async () => { answer.resolve(snapshot({ request_id: "r2", overall_bytes_done: 20 * MB, bytes_done: 20 * MB })); });
  await tick();
  expect(useAppStore.getState().download?.request_id).toBe("r2");
  expect(status()?.textContent).toContain("Downloading and checking model files…");
  expect(status()?.textContent).toContain("(20%)");

  // r2 has ended by the time Cancel reaches the backend, which no longer reports it to Cancel's own
  // read; its end event is still on its way, so the row stays. Nothing to retry, nothing to report.
  // Only a read made at once after the cancel answer is Cancel's own; the row's polls come later.
  let cancelsRead = false;
  cancel.mockImplementation(async () => {
    cancelsRead = true;
    setTimeout(() => { cancelsRead = false; }, 0);
    return false;
  });
  read.mockImplementation(async () => {
    if (!cancelsRead) return snapshot({ request_id: "r2" });
    cancelsRead = false;
    return null;
  });
  await act(async () => { button("Cancel download")!.click(); });
  await tick(6000);
  expect(cancel.mock.calls).toEqual([["r2"]]);
  expect(status()?.textContent).toContain("Cancelling...");
  expect(status()?.textContent).not.toContain("Could not cancel");
  await fire(() => on.cancelled!({ request_id: "r2", repo_id: "owner/model" }));
  expect(status()?.textContent).toContain("Download cancelled.");
});

it("a failed read is tried again, before the first answer and while an adopted download runs", async () => {
  vi.useFakeTimers();
  const tick = async (ms = 0) => { await act(async () => { await vi.advanceTimersByTimeAsync(ms); }); };
  const fault = { error: { code: "internal", retryable: true, message: "The state read failed." } };
  const read = vi.spyOn(api, "getDownloadState").mockRejectedValueOnce(fault);
  await act(async () => { root.render(<App />); });
  await tick();
  expect(container.textContent).toContain("The state read failed.");
  expect(status()).toBeNull();
  // The next poll adopts the running download, still being planned.
  read.mockResolvedValueOnce(snapshot({ kind: "whole_repo", stage: "preparing", overall_bytes_done: 0, overall_bytes_total: 0 }));
  await tick(1600);
  expect(status()?.textContent).toContain("Preparing download");
  // A poll fails while it may still end with no event; the polls go on, and two answers without it
  // end it.
  read.mockRejectedValueOnce(fault).mockResolvedValue(null);
  await tick(1600);
  expect(status()?.textContent).toContain("Preparing download");
  await tick(1600);
  await tick(1600);
  expect(status()).toBeNull();
});

it("a reload during cancellation shows Cancelling", async () => {
  vi.spyOn(api, "getDownloadState").mockResolvedValue(snapshot({ cancel_requested: true }));
  await mount();
  const cancelling = button("Cancelling...");
  expect(cancelling?.disabled).toBe(true);
  expect(button("Cancel download")).toBeUndefined();
});

it("a null snapshot never clears a download started here, and adopting twice changes nothing", async () => {
  const { kind: _kind, cancel_requested: _cancel, ...started } = snapshot();
  useAppStore.setState({ download: { ...started, request_id: "r1", status: "downloading", stage: "preparing", overall_bytes_done: 0, overall_bytes_total: 0 } });
  const before = useAppStore.getState().download;
  vi.spyOn(api, "getDownloadState").mockResolvedValue(null);
  await mount(true);
  expect(useAppStore.getState().download).toBe(before);

  await act(async () => root.render(null));
  useAppStore.setState(fresh, true);
  vi.spyOn(api, "getDownloadState").mockResolvedValue(snapshot());
  await mount(true);
  const adopted = useAppStore.getState().download;
  expect(adopted).toMatchObject({ request_id: "r1", status: "downloading", overall_bytes_done: 40 * MB });
  await act(async () => { useAppStore.getState().adoptDownload(snapshot()); });
  expect(useAppStore.getState().download).toEqual(adopted);
});

it("an adopted download that ends with no event goes once the backend stops reporting it", async () => {
  vi.useFakeTimers();
  // A whole-repo download that was still being planned: it may end by asking for a review, with no event.
  const read = vi.spyOn(api, "getDownloadState").mockResolvedValue(snapshot({ kind: "whole_repo", stage: "preparing", overall_bytes_done: 0, overall_bytes_total: 0 }));
  await act(async () => { root.render(<App />); });
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  expect(status()?.textContent).toContain("Preparing download");
  read.mockResolvedValue(null);
  // One read without it keeps it, for an end event on its way; the next one ends it.
  await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
  expect(status()?.textContent).toContain("Preparing download");
  await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
  expect(status()).toBeNull();
  const reads = read.mock.calls.length;
  await act(async () => { await vi.advanceTimersByTimeAsync(10_000); });
  expect(read.mock.calls.length).toBe(reads);
});

it("a Start clicked before the first read answers gives way to the running download", async () => {
  vi.useFakeTimers();
  const answer = deferred<DownloadSnapshot | null>();
  const read = vi.spyOn(api, "getDownloadState").mockReturnValueOnce(answer.promise);
  let refuse!: (error: unknown) => void;
  vi.spyOn(api, "downloadModel").mockReturnValue(new Promise((_, reject) => { refuse = reject; }));
  await act(async () => { root.render(<App />); });
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  await act(async () => { button("Start download")!.click(); });
  expect(useAppStore.getState().download?.repo_id).toBe("owner/other");

  read.mockResolvedValue(snapshot());
  await act(async () => { answer.resolve(snapshot()); });
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  // The download started here keeps its place until its answer comes.
  expect(useAppStore.getState().download?.repo_id).toBe("owner/other");
  await act(async () => {
    refuse({ error: { code: "conflict", retryable: false, message: "A model download is already active. Cancel it or wait for it to finish." } });
  });
  await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
  expect(useAppStore.getState().download).toMatchObject({ request_id: "r1", repo_id: "owner/model", status: "downloading", adopted: true });
  expect(button("Cancel download")).toBeDefined();
});

it("an event of a download this window does not show reads the state again", async () => {
  vi.useFakeTimers();
  // Nothing ran at the first read; a download started meanwhile (from another window, say).
  const read = vi.spyOn(api, "getDownloadState").mockResolvedValueOnce(null);
  await act(async () => { root.render(<App />); });
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  expect(status()).toBeNull();
  read.mockResolvedValue(snapshot({ request_id: "r5", overall_bytes_done: 10 * MB, bytes_done: 10 * MB }));
  await fire(() => on.progress!(progress("r5", 10)));
  await act(async () => { await vi.advanceTimersByTimeAsync(1100); });
  expect(useAppStore.getState().download).toMatchObject({ request_id: "r5", adopted: true });
  expect(status()?.textContent).toContain("(10%)");
  // Its own events now apply directly, with no further reads.
  const reads = read.mock.calls.length;
  await fire(() => on.progress!(progress("r5", 30)));
  await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
  expect(status()?.textContent).toContain("(30%)");
  expect(read.mock.calls.length).toBe(reads);
});

// @vitest-environment jsdom
// Basics' Picture file: what it offers, what it hands on and what it says about a file.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type AdvancedOptions, type LaunchCheck, type LocalModel, type PictureFiles, type ServerConfig } from "../src/api/tauri";
import { TopCardContainer } from "../src/components/home/TopCard";
import type { CheckQueue } from "../src/lib/checkQueue";
import { useAppStore } from "../src/store/appStore";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(null) }));

const OWN = "D:\\models\\a\\mmproj-F16.gguf";
const OTHER = "D:\\models\\a\\mmproj-Q8_0.gguf";
const ELSEWHERE = "E:\\old\\mmproj-old.gguf";
const file = (path: string, fits = true) => ({ name: path.split("\\").at(-1)!, path, size_bytes: 1, fits });
const FOUND: PictureFiles = { files: [file(OWN), file(OTHER)], guess: OWN };
const modelOf = (picture_files?: PictureFiles): LocalModel => ({ name: "a.gguf", path: "D:\\models\\a\\a.gguf", size_bytes: 1, context_length: null, picture_files });

let container: HTMLDivElement;
let root: Root;
const changed = vi.fn<(config: ServerConfig) => void>();
const capabilities = vi.spyOn(api, "getAdvancedCapabilities");
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  changed.mockClear();
  capabilities.mockReset().mockResolvedValue({ mmproj: [], batch_size: [] });
  vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({});
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "getLaunchPolicyFeatures").mockResolvedValue({ checks_launches: true, replaces_ion_defaults: false });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
});

const settle = (ms = 0) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
async function render(advanced: AdvancedOptions | null, { found = FOUND, os = "windows", check = null, extra_args = null }: { found?: PictureFiles; os?: string; check?: LaunchCheck | null; extra_args?: string | null } = {}) {
  await act(async () => useAppStore.setState({ platform: { os, engine: os === "macos" ? "mlx" : "llamacpp" } as never, models: [modelOf(found)] }));
  const config: ServerConfig = { model_path: modelOf().path, host: "127.0.0.1", port: 8080, advanced, extra_args };
  const queue: CheckQueue = {
    setConfigs() {}, setRevision() {}, revision: () => "r1", recheck() {}, hold() {}, idle: async () => {},
    answer: () => (check ? { check, error: null, revision: "r1", transientSince: null, checkedAt: 1 } : null),
    pending: () => false, subscribe: () => () => {}, stop() {},
  };
  await act(async () => root.render(
    <TopCardContainer card={{ kind: "config", rowId: `model:${config.model_path}`, config, label: "Selected", setupName: null }} queue={queue} signIn={null} signInConfig={null}
      tab="basics" onConfigChange={changed} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />,
  ));
  await settle();
}
const field = <T extends HTMLElement = HTMLSelectElement>() => container.querySelector<T>("#advanced-mmproj");
const row = () => field<HTMLElement>()!.closest("[data-field-row]")!;
const options = () => [...field()!.options].map((option) => option.textContent);
const button = (name: string) => [...row().querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent) === name);
/** The whole of what the row says of the found files. */
const note = () => [...row().querySelectorAll("span")].find((span) => span.childElementCount === 0 && /\bfiles? found\b/i.test(span.textContent!))?.textContent ?? null;
const alertText = () => row().querySelector("[data-field-alert]")?.textContent ?? null;
const invalidNotice = () => container.querySelector('[data-notice="invalid"]')?.textContent ?? null;
const pick = (value: string) => act(async () => {
  field()!.value = value;
  field()!.dispatchEvent(new Event("change", { bubbles: true }));
});
const type = (text: string) => act(async () => {
  const input = field<HTMLInputElement>()!;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
  input.dispatchEvent(new Event("input", { bubbles: true }));
});
const enterPath = () => act(async () => button("Enter the path of another Picture file")!.click());
/** The options the card hands on, once its edits have settled. */
async function handedOn() {
  await settle(450);
  return changed.mock.lastCall?.[0].advanced;
}

it("offers the files ion found, marks its best guess, and chooses none by itself", async () => {
  await render({ batch_size: 64 });
  expect(options()).toEqual(["None", "mmproj-F16.gguf (best guess)", "mmproj-Q8_0.gguf"]);
  expect([field()!.value, note(), button("Reset Picture file")]).toEqual(["", "2 files found", undefined]);
  await settle(450);
  expect(changed).not.toHaveBeenCalled();
  await pick(OWN);
  expect(await handedOn()).toEqual({ batch_size: 64, mmproj: OWN });
  expect([field()!.value, field()!.title, note()]).toEqual([OWN, OWN, null]);
  await pick("");
  expect(await handedOn()).toEqual({ batch_size: 64 });
  await pick(OTHER);
  await act(async () => button("Reset Picture file")!.click());
  expect([field()!.value, await handedOn()]).toEqual(["", { batch_size: 64 }]);
});

it("says how many files are there, also when there is none, and not whether one is used", async () => {
  const one = { files: [file(OWN)], guess: OWN };
  await render(null, { found: one });
  expect(note()).toBe("1 file found");
  // The engine gets this file without the field.
  await render(null, { found: one, extra_args: `--mmproj ${OWN}` });
  expect([field()!.value, note()]).toEqual(["", "1 file found"]);
  await render(null, { found: { files: [], guess: null } });
  expect(row().textContent).toContain("No file found near the model");
  expect(options()).toEqual(["None"]);
});

it("tells files of one name apart by their folder", async () => {
  await render(null, { found: { files: [file("D:\\models\\a\\mmproj.gguf"), file("D:\\models\\b\\mmproj.gguf")], guess: null } });
  expect(options()).toEqual(["None", "a/mmproj.gguf", "b/mmproj.gguf"]);
});

it("lists a found file once on Windows when it is saved with other slashes or letters, and leaves the value alone", async () => {
  const saved = "d:/models/A/MMPROJ-f16.gguf";
  await render({ mmproj: saved });
  expect(options()).toEqual(["None", "MMPROJ-f16.gguf (best guess)", "mmproj-Q8_0.gguf"]);
  expect([field()!.value, field()!.title]).toEqual([saved, saved]);
  await settle(450);
  expect(changed).not.toHaveBeenCalled();
  // Where names may differ in letters alone, the found one of the saved spelling is meant.
  const twins = [file("D:\\models\\a\\MMPROJ.gguf"), file("D:\\models\\a\\mmproj.gguf")];
  await render({ mmproj: twins[1].path }, { found: { files: twins, guess: twins[0].path } });
  expect(options()).toEqual(["None", "MMPROJ.gguf (best guess)", "mmproj.gguf"]);
  // Elsewhere they are two files.
  await render({ mmproj: "/m/MMPROJ.gguf" }, { os: "linux", found: { files: [{ ...file("/m/mmproj.gguf"), name: "mmproj.gguf" }], guess: "/m/mmproj.gguf" } });
  expect(options()).toEqual(["None", "mmproj.gguf (best guess)", "MMPROJ.gguf"]);
});

it("takes the full path of a file ion did not find, and goes back to the list with it", async () => {
  await render(null);
  await enterPath();
  const input = field<HTMLInputElement>()!;
  expect([input.tagName, input.value, document.activeElement === input]).toEqual(["INPUT", "", true]);
  await type(` ${ELSEWHERE} `);
  await act(async () => { input.blur(); });
  expect(await handedOn()).toEqual({ mmproj: ELSEWHERE });
  await act(async () => button("Choose Picture file from the list")!.click());
  expect([field()!.tagName, field()!.value, document.activeElement === field()]).toEqual(["SELECT", ELSEWHERE, true]);
  expect(options()).toEqual(["None", "mmproj-F16.gguf (best guess)", "mmproj-Q8_0.gguf", "mmproj-old.gguf"]);
  // Only looking at the path changes nothing.
  changed.mockClear();
  await enterPath();
  expect(field<HTMLInputElement>()!.value).toBe(ELSEWHERE);
  await settle(450);
  expect(changed).not.toHaveBeenCalled();
  await act(async () => button("Reset Picture file")!.click());
  expect([field()!.tagName, await handedOn()]).toEqual(["SELECT", null]);
});

it("holds Start and saves while a typed path is not a full one, for the computer's own kind of path", async () => {
  await render(null);
  await enterPath();
  for (const path of ["mmproj.gguf", "models\\mmproj.gguf", "D:mmproj.gguf", "\\models\\mmproj.gguf"]) {
    await type(path);
    expect([path, alertText(), field<HTMLInputElement>()!.getAttribute("aria-invalid")]).toEqual([path, "Enter the full path, starting with its drive or root.", "true"]);
    expect(invalidNotice()).toBe("Start and saving wait for a valid value: Picture file (Basics)");
  }
  for (const path of ["d:/m.gguf", "\\\\server\\share\\m.gguf", ""]) {
    await type(path);
    expect([path, alertText(), invalidNotice()]).toEqual([path, null, null]);
  }
  await render({ mmproj: "/m/mmproj.gguf" }, { os: "linux" });
  expect(alertText()).toBeNull();
});

it("keeps a saved file that is gone in sight, with the refusal, until it is removed", async () => {
  const text = `The picture file is missing: ${ELSEWHERE}. Put it back, or take it out of this setup.`;
  const check = { outcome: "refuse", transient: false, blocks_save: false, headline: text, findings: [{ field: "advanced/mmproj", text }], actions: [], working: [] } as unknown as LaunchCheck;
  await render({ mmproj: ELSEWHERE }, { check });
  expect([field()!.value, field()!.selectedOptions[0].textContent, alertText(), field()!.getAttribute("aria-invalid")]).toEqual([ELSEWHERE, "mmproj-old.gguf", text, "true"]);
  await pick("");
  expect([options().includes("mmproj-old.gguf"), await handedOn()]).toEqual([false, null]);
});

it("shows no row for an engine that takes no picture file, unless one is set, which can only be cleared", async () => {
  capabilities.mockResolvedValue({ batch_size: [] });
  await render(null);
  expect(field()).toBeNull();
  await render({ batch_size: 64, mmproj: OWN });
  expect([field()!.value, field()!.disabled, alertText()]).toEqual([OWN, true, "This engine cannot use a picture file. Reset the field."]);
  expect(button("Enter the path of another Picture file")).toBeUndefined();
  await act(async () => button("Reset Picture file")!.click());
  expect([field(), await handedOn()]).toEqual([null, { batch_size: 64 }]);
});

it("holds the row still while the engine's options are read, and offers Retry when that fails", async () => {
  let fail!: (reason: Error) => void;
  capabilities.mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
  await render({ mmproj: OWN });
  expect([field()!.value, field()!.disabled, alertText()]).toEqual([OWN, true, null]);
  await act(async () => { fail(new Error("no")); });
  expect(row().textContent).toContain("Could not read the engine\u2019s supported options.");
  await act(async () => button("Retry")!.click());
  expect([field()!.disabled, button("Retry")]).toEqual([false, undefined]);
});

it("shows no row on MLX", async () => {
  await render({ mmproj: "/m/mmproj.gguf" }, { os: "macos" });
  expect(container.querySelector("#top-card-port")).not.toBeNull();
  expect(field()).toBeNull();
});

it("is named by its label and described by its help", async () => {
  await render(null);
  expect(container.querySelector('label[for="advanced-mmproj"]')?.textContent).toBe("Picture file");
  const description = field()!.getAttribute("aria-describedby")!.split(" ").map((id) => document.getElementById(id)!.textContent).join(" ");
  expect(description).toContain("ion never chooses one by itself");
  expect(description).toMatch(/2 files found$/);
});

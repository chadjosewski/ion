// What the top card reads of its check, straight from the function: also the states the panel never
// renders, such as a launch record left beside a server that is not ion's own.
import { describe, expect, it } from "vitest";
import type { LaunchCheck, LaunchRecord, ServerConfig, ServerState } from "../api/tauri";
import { cardCheck } from "./cardCheck";
import type { TopCard } from "./homeModel";
import type { CheckAnswer } from "./rowState";

type Input = Parameters<typeof cardCheck>[0];

const cfg: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080 };
const launch = (size: string): LaunchRecord => ({ engine: "llamacpp", program: "llama-server", program_source: null, args: [{ provenance: "ion", words: ["--ctx-size", size], note: null }], env: [], config_files: [] });
const admit: LaunchCheck = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const answer = (check: LaunchCheck): CheckAnswer => ({ check, error: null, revision: "r1", transientSince: null, checkedAt: 1 });
const checked = answer({ ...admit, launch: launch("8192") });
const ready: ServerState = { id: 3, phase: "ready", pid: 42, stop_error: null, config: cfg, launch: launch("4096") };
const signIn = { endpoint: "127.0.0.1:8080", preset_id: "p0", since: "7" };
const selected: TopCard = { kind: "config", rowId: "setup:p1", config: cfg, label: "Selected", setupName: "Long context" };
const running: TopCard = { kind: "running", owner: "managed", rowId: "setup:p1", config: cfg, setupName: "Long context" };

/** A selected preset whose check, for another context size, came while ion's own server runs. */
const read = (extra: Partial<Input> = {}) => cardCheck({
  card: selected, cardConfig: cfg, current: cfg, editPending: false, hasInvalid: false, answer: checked, pending: false,
  revision: "r1", now: 2, checksLaunches: true, refusal: null, giveUp: null, server: ready, signIn: null, pathsBusy: false,
  pathsRevision: 0, settingsRevision: 0, currentConfirmation: null, ...extra,
});

describe("the restart preview", () => {
  const shown = (extra: Partial<Input> = {}) => read(extra).restartShown;

  it("shows while ion's own server runs, for another launch and for the same one", () => {
    expect(shown()).toBe(true);
    expect(shown({ answer: answer({ ...admit, launch: launch("4096") }) })).toBe(true);
  });

  it("does not show on a card that edits no configuration", () => {
    expect(shown({ cardConfig: null })).toBe(false);
  });

  it("does not show unless ion's own server is the one to switch from, whatever launch record is left", () => {
    const stopped: ServerState = { ...ready, phase: "stopped" };
    const beside = read({ server: stopped, signIn });
    expect([beside.target, beside.restartShown]).toEqual(["sign_in", false]);
    const none = read({ server: stopped });
    expect([none.target, none.restartShown]).toEqual([null, false]);
  });

  it("does not show without a check of what the panel holds", () => {
    expect(shown({ answer: null })).toBe(false);
    expect(shown({ editPending: true })).toBe(false);
  });

  it("does not show when either launch record is missing", () => {
    expect(shown({ server: { ...ready, launch: undefined } })).toBe(false);
    expect(shown({ answer: answer(admit) })).toBe(false);
  });
});

it("gives the running card no check state of its own, and no Start", () => {
  const none = { kind: "no_info", text: "", context: null, rechecking: false, pending: false, checkedAt: null };
  const answered = read({ card: running });
  expect([answered.view, answered.startable]).toEqual([none, false]);
  expect(read({ card: running, answer: null }).view).toEqual(none);
});

it("reads a check as a switch's only on a card that shows a server or a configuration", () => {
  expect(read().preview).toBe(true);
  expect(read({ card: running }).preview).toBe(true);
  expect(read({ card: { kind: "empty" }, cardConfig: null, current: null, answer: null }).preview).toBe(false);
});

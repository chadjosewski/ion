import { invoke } from "@tauri-apps/api/core";
import { expect, it, vi } from "vitest";
import { api, type LocalModel, type Preset } from "../src/api/tauri";
import { homeRows } from "../src/lib/homeModel";
import { presetConfig } from "../src/lib/launchPolicy";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

it("round-trips advanced fields through preset, last-used, and launch IPC paths", async () => {
  const advanced = { temperature: 0, seed: 42, batch_size: 64 };
  const preset: Preset = { id: "p1", name: "Test", model_path: "/model.gguf", host: "127.0.0.1", port: 8080, created_at: 0, advanced };
  const model: LocalModel = { name: "model.gguf", path: preset.model_path, size_bytes: 1, context_length: null, incomplete: null };
  const config = presetConfig(preset);
  expect(config.preset_id).toBe("p1");
  const rows = homeRows([model], {
    presets: [preset], default_id: null,
    last_used: { config, preset_id: preset.id, per_model: { [preset.model_path]: { advanced } } },
  }, config);
  expect(rows.map(row => row.config.advanced)).toEqual([advanced, advanced]);
  expect(rows[0].config.preset_id).toBeUndefined();
  expect(rows[1].config.preset_id).toBe("p1");
  await api.createPreset(preset.name, config.model_path, config.host, config.port, config);
  await api.updatePreset(preset.id, preset.name, config.model_path, config.host, config.port, config);
  await api.checkLaunch(config);
  await api.startServer(config, false, preset.id);
  for (const method of ["create_preset", "update_preset"]) {
    expect(invoke).toHaveBeenCalledWith(method, expect.objectContaining({ advanced }));
  }
  for (const method of ["check_launch", "start_server"]) {
    expect(invoke).toHaveBeenCalledWith(method, expect.objectContaining({ config: expect.objectContaining({ advanced }) }));
  }
  const legacy = { ...preset };
  delete legacy.advanced;
  expect(presetConfig(legacy)).not.toHaveProperty("advanced");
});

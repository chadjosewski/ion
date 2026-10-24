import { create } from "zustand";
import type {
  CatalogEntry,
  LocalModel,
  PlatformInfo,
  Preset,
  ServerConfig,
  ServerStatus,
} from "../api/tauri";

export type Page = "dashboard" | "models" | "server" | "presets" | "doctor" | "settings";

export interface LogLine {
  ts: number;
  stream: "stdout" | "stderr";
  message: string;
}

export interface DownloadState {
  repo_id: string;
  current_file: string;
  file_index: number;
  total_files: number;
  bytes_done: number;
  bytes_total: number;
  overall_bytes_done: number;
  overall_bytes_total: number;
  status: "downloading" | "finished" | "error";
  error?: string;
}

const MAX_LOG_LINES = 500;

interface AppState {
  // Platform (OS + inference engine), loaded once at startup
  platform: PlatformInfo | null;
  setPlatform: (platform: PlatformInfo) => void;

  // Navigation
  page: Page;
  setPage: (page: Page) => void;

  // Server status (from HTTP probe)
  serverStatus: ServerStatus | null;
  setServerStatus: (status: ServerStatus) => void;

  // Server config (what we intend to launch)
  serverConfig: ServerConfig;
  setServerConfig: (patch: Partial<ServerConfig>) => void;

  // Models list
  models: LocalModel[];
  setModels: (models: LocalModel[]) => void;

  // Catalog + HF auth
  catalog: CatalogEntry[];
  setCatalog: (catalog: CatalogEntry[]) => void;
  hfAuthed: boolean;
  setHfAuthed: (v: boolean) => void;

  // Download state (one active download at a time)
  download: DownloadState | null;
  setDownload: (d: DownloadState | null) => void;
  patchDownload: (patch: Partial<DownloadState>) => void;

  // Presets
  presets: Preset[];
  defaultPresetId: string | null;
  setPresetStore: (presets: Preset[], defaultId: string | null) => void;

  // Logs (bounded circular buffer)
  logs: LogLine[];
  appendLog: (line: LogLine) => void;
  clearLogs: () => void;

  // Runtime flags
  isStarting: boolean;
  setStarting: (v: boolean) => void;
  startError: string | null;
  setStartError: (v: string | null) => void;
}

export const useAppStore = create<AppState>((set) => ({
  platform: null,
  setPlatform: (platform) => set({ platform }),

  page: "dashboard",
  setPage: (page) => set({ page }),

  serverStatus: null,
  setServerStatus: (serverStatus) => set({ serverStatus }),

  serverConfig: {
    model_path: "",
    host: "127.0.0.1",
    port: 8080,
  },
  setServerConfig: (patch) =>
    set((s) => ({ serverConfig: { ...s.serverConfig, ...patch } })),

  models: [],
  setModels: (models) => set({ models }),

  catalog: [],
  setCatalog: (catalog) => set({ catalog }),
  hfAuthed: false,
  setHfAuthed: (hfAuthed) => set({ hfAuthed }),

  download: null,
  setDownload: (download) => set({ download }),
  patchDownload: (patch) =>
    set((s) => (s.download ? { download: { ...s.download, ...patch } } : s)),

  presets: [],
  defaultPresetId: null,
  setPresetStore: (presets, defaultPresetId) => set({ presets, defaultPresetId }),

  logs: [],
  appendLog: (line) =>
    set((s) => {
      const next = s.logs.length >= MAX_LOG_LINES ? s.logs.slice(-MAX_LOG_LINES + 1) : s.logs;
      return { logs: [...next, line] };
    }),
  clearLogs: () => set({ logs: [] }),

  isStarting: false,
  setStarting: (isStarting) => set({ isStarting }),
  startError: null,
  setStartError: (startError) => set({ startError }),
}));

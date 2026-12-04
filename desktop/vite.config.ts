import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// Vite runs this file in Node. @types/node is not installed, so declare the
// one Node global it reads.
declare const process: { env: Record<string, string | undefined> };

const host = process.env.TAURI_DEV_HOST;

export default defineConfig(async () => ({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // .omc/ is Claude session state, rewritten constantly; watching it
      // reloads the window mid-task. Rust sources and the workspace's
      // target directory are not frontend inputs.
      ignored: ["**/src-tauri/**", "**/.omc/**", "**/target/**", "**/crates/**"],
    },
  },
}));

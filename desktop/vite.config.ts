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
      // target/ are not frontend inputs. Vite matches these globs against
      // absolute paths, so desktop/target/ is anchored by its parent's name.
      ignored: ["**/src-tauri/**", "**/.omc/**", "**/desktop/target/**", "**/crates/**"],
    },
  },
}));

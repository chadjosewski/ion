import type { JSX } from "react";
import { SectionCard } from "./SectionCard";

/** ion's version and what it is built with. */
export function About({ version, engine }: { version: string | undefined; engine: "mlx" | "llamacpp" | undefined }): JSX.Element {
  return (
    <SectionCard title="About">
      <div className="text-sm mb-1">ion {version ?? ""}</div>
      <div className="text-[11px] text-zinc-500">
        Built with Tauri 2 · Rust · React 19{engine && ` · ${engine === "llamacpp" ? "llama.cpp" : "MLX"}`}
      </div>
      <div className="text-[11px] text-zinc-500 mt-0.5">
        Local LLM inference. Full GPU memory. No cloud required.
      </div>
    </SectionCard>
  );
}

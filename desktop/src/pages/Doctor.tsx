import { useEffect, useState, type JSX } from "react";
import { api, type CheckStatus, type DoctorReport, type HardwareInfo } from "../api/tauri";
import { formatError } from "../lib/errorText";
import { useAppStore } from "../store/appStore";

function StatusIcon({ status }: { status: CheckStatus }) {
  if (status === "pass") {
    return (
      <svg
        width="16"
        height="16"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2.5"
        className="text-cyan-400 flex-shrink-0"
      >
        <path d="M22 11.1V12a10 10 0 11-5.9-9.1" />
        <path d="M22 4L12 14.01l-3-3" />
      </svg>
    );
  }
  if (status === "warn") {
    return (
      <svg
        width="16"
        height="16"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2.5"
        className="text-orange-400 flex-shrink-0"
      >
        <path d="M10.3 3.9L1.8 18a2 2 0 001.7 3h17a2 2 0 001.7-3L13.7 3.9a2 2 0 00-3.4 0z" />
        <path d="M12 9v4M12 17h.01" />
      </svg>
    );
  }
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2.5"
      className="text-rose-400 flex-shrink-0"
    >
      <circle cx="12" cy="12" r="10" />
      <path d="M15 9l-6 6M9 9l6 6" />
    </svg>
  );
}

/** This computer's processor, GPU, operating system and memory, with the GPU carve-out where the
 *  system reserves one. */
export function SystemSection(props: { hardware: HardwareInfo | null; engine?: "mlx" | "llamacpp" }): JSX.Element {
  const { hardware, engine } = props;
  return (
    <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl mt-4">
      <div className="px-5 py-3 border-b border-zinc-800 text-xs uppercase tracking-wider text-zinc-500">System</div>
      <div className="px-5 py-4 text-xs text-zinc-400 space-y-1 mono">
        {hardware ? (
          <>
            <div>{`${engine === "mlx" ? "Chip" : "CPU"}: ${hardware.cpu_name}`}</div>
            {engine === "llamacpp" && <div>{`GPU: ${hardware.gpu_name ?? "not detected"}`}</div>}
            <div>{`${hardware.os_name}: ${hardware.os_version}`}</div>
            <div>
              {`Memory: ${hardware.used_memory_gb} used / ${hardware.free_memory_gb} free / ${hardware.total_memory_gb} total (GB)`}
              {hardware.gpu_carveout_gb !== null
                && ` · ${hardware.system_memory_gb} GB system RAM + ${hardware.gpu_carveout_gb} GB GPU carve-out`}
            </div>
          </>
        ) : (
          <div className="text-zinc-600">Loading...</div>
        )}
      </div>
    </div>
  );
}

export function Doctor() {
  const [report, setReport] = useState<DoctorReport | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [lastRunAt, setLastRunAt] = useState<Date | null>(null);
  // Allow long command details to wrap on Linux and Windows. Storage paths
  // wrap on every platform.
  const wrapDetails = useAppStore((s) => s.platform?.os !== "macos");
  const engine = useAppStore((s) => s.platform?.engine);
  const [hardware, setHardware] = useState<HardwareInfo | null>(null);
  const [hardwareError, setHardwareError] = useState<string | null>(null);

  const readHardware = () => {
    api
      .getHardwareInfo()
      .then((info) => {
        setHardware(info);
        setHardwareError(null);
      })
      .catch((e) => setHardwareError(formatError(e, "Herd could not read this computer's hardware.")));
  };

  const runChecks = async () => {
    setLoading(true);
    setError(null);
    try {
      const r = await api.runDoctorChecks();
      setReport(r);
      setLastRunAt(new Date());
    } catch (e) {
      setError(formatError(e, "Herd could not run Doctor. Try again."));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    runChecks();
    readHardware();
  }, []);

  const overallStatus: CheckStatus | null = report
    ? report.fail_count > 0
      ? "fail"
      : report.warn_count > 0
      ? "warn"
      : "pass"
    : null;

  const summaryStyle =
    overallStatus === "pass"
      ? {
          bg: "bg-cyan-900/10 border-cyan-800/40",
          text: "text-cyan-300",
          title: "Herd is healthy",
        }
      : overallStatus === "warn"
      ? {
          bg: "bg-orange-500/5 border-orange-500/30",
          text: "text-orange-300",
          title: "Minor issues — Herd will still work",
        }
      : overallStatus === "fail"
      ? {
          bg: "bg-rose-500/5 border-rose-500/30",
          text: "text-rose-300",
          title: "Attention required",
        }
      : null;

  return (
    <div className="px-8 py-6">
      <div className="flex items-center justify-between mb-6">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">Doctor</h1>
          <p className="text-xs text-zinc-500 mt-1">
            System health checks for Herd's 5 journey checkpoints
          </p>
        </div>
        <button
          onClick={() => {
            void runChecks();
            readHardware();
          }}
          disabled={loading}
          className="px-4 py-2 text-sm bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 rounded-lg border border-zinc-700 flex items-center gap-2"
        >
          <svg
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            className={loading ? "animate-spin" : ""}
          >
            <path d="M3 12a9 9 0 0115-6.7L21 8M21 3v5h-5" />
          </svg>
          {loading ? "Running..." : "Re-run checks"}
        </button>
      </div>

      {error && (
        <div className="bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3 mb-4">
          {error}
        </div>
      )}

      {hardwareError && (
        <div className="bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3 mb-4">
          {`Hardware detection failed: ${hardwareError}`}
        </div>
      )}

      {summaryStyle && report && (
        <div className={`border rounded-xl p-4 mb-5 flex items-center gap-3 ${summaryStyle.bg}`}>
          <StatusIcon status={overallStatus!} />
          <div className="flex-1">
            <div className={`text-sm font-semibold ${summaryStyle.text}`}>{summaryStyle.title}</div>
            <div className="text-xs text-zinc-400">
              {report.pass_count} passed
              {report.warn_count > 0 && (
                <>
                  {" · "}
                  <span className="text-orange-400">{report.warn_count} warning{report.warn_count === 1 ? "" : "s"}</span>
                </>
              )}
              {report.fail_count > 0 && (
                <>
                  {" · "}
                  <span className="text-rose-400">{report.fail_count} failure{report.fail_count === 1 ? "" : "s"}</span>
                </>
              )}
            </div>
          </div>
          {lastRunAt && (
            <div className="text-[10px] text-zinc-500 mono">
              Last run {lastRunAt.toTimeString().slice(0, 8)}
            </div>
          )}
        </div>
      )}

      {!report && !error && (
        <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-8 text-center">
          <div className="text-sm text-zinc-400">Running checks...</div>
        </div>
      )}

      {report && (
        <div className="space-y-4">
          {report.sections.map((section, i) => (
            <div
              key={section.title}
              className="bg-zinc-800/40 border border-zinc-800 rounded-xl overflow-hidden"
            >
              <div className="px-5 py-3 border-b border-zinc-800 text-xs uppercase tracking-wider text-zinc-500">
                {i + 1}. {section.title}
              </div>
              <div className="divide-y divide-zinc-800">
                {section.checks.map((check) => (
                  <div key={check.id} className="px-5 py-3">
                    <div className="flex items-center gap-3">
                      <StatusIcon status={check.status} />
                      <div className="flex-1 text-sm">{check.label}</div>
                      <div
                        className={`text-xs mono ${
                          wrapDetails || section.title === "Storage"
                            ? "text-right min-w-0 max-w-[65%] wrap-anywhere "
                            : ""
                        }${
                          check.status === "pass"
                            ? "text-zinc-400"
                            : check.status === "warn"
                            ? "text-orange-400"
                            : "text-rose-400"
                        }`}
                      >
                        {check.detail}
                      </div>
                    </div>
                    {check.hint && (
                      <div className="mt-1.5 ml-7 text-[11px] text-zinc-500">
                        {check.hint}
                      </div>
                    )}
                  </div>
                ))}
              </div>
            </div>
          ))}
        </div>
      )}

      <SystemSection hardware={hardware} engine={engine} />
    </div>
  );
}

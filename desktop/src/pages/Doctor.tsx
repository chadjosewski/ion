import { useEffect, useLayoutEffect, useRef, useState, type JSX, type ReactNode, type RefObject } from "react";
import { api, type CheckResult, type CheckSection, type CheckStatus, type DoctorReport, type HardwareInfo } from "../api/tauri";
import { FullText } from "../components/ui/FullText";
import { Paged } from "../components/ui/Paged";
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

/** The most a check takes without a hint: its label and its detail, the row's padding and its border. */
const CHECK_PX = 57;
/** What a hint adds under them: two lines. */
const HINT_PX = 34;
/** The picker that pages a column's checks, with its gap. */
const PICKER_PX = 30;
/** The column body's own padding. */
const BODY_PAD_PX = 8;
/** Checks a page shows before the column has been measured (and where nothing is laid out). */
const UNMEASURED_CHECKS = 3;

const checkPx = (check: CheckResult) => CHECK_PX + (check.hint ? HINT_PX : 0);

/** The most checks a page can hold so that every page of that size fits `room`; all of them when they
 *  fit without a picker. */
export function checksPerPage(checks: CheckResult[], room: number): number {
  const fits = (size: number, space: number) => {
    for (let first = 0; first < checks.length; first += size) {
      if (checks.slice(first, first + size).reduce((sum, check) => sum + checkPx(check), 0) > space) return false;
    }
    return true;
  };
  if (fits(checks.length, room)) return Math.max(1, checks.length);
  for (let size = checks.length - 1; size > 1; size--) if (fits(size, room - PICKER_PX)) return size;
  return 1;
}

/** How many checks a page of the column shows: as many as its body's height holds. */
function useChecksThatFit(checks: CheckResult[]): [RefObject<HTMLDivElement | null>, number] {
  const ref = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState<number | null>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const read = () => setHeight(el.clientHeight);
    read();
    const observer = new ResizeObserver(read);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return [ref, height === null ? UNMEASURED_CHECKS : checksPerPage(checks, height - BODY_PAD_PX)];
}

/** One column of the grid: a heading over a body that takes the rest of the row's height. */
function Column({ title, children, bodyRef }: { title: ReactNode; children: ReactNode; bodyRef?: RefObject<HTMLDivElement | null> }): JSX.Element {
  return (
    <section className="flex h-full min-h-0 min-w-0 flex-col rounded-xl border border-zinc-800 bg-zinc-800/40">
      <h2 className="shrink-0 border-b border-zinc-800 px-4 py-2.5 short:py-1 text-xs font-normal uppercase tracking-wider text-zinc-500">{title}</h2>
      <div ref={bodyRef} className="min-h-0 flex-1">{children}</div>
    </section>
  );
}

const DETAIL_TONE: Record<CheckStatus, string> = { pass: "text-zinc-400", warn: "text-orange-400", fail: "text-rose-400" };

/** A checkpoint's checks, as many at a time as its column holds; a picker names which of how many show. */
function SectionColumn({ section, index }: { section: CheckSection; index: number }): JSX.Element {
  const [bodyRef, size] = useChecksThatFit(section.checks);
  return (
    <Column title={`${index + 1}. ${section.title}`} bodyRef={bodyRef}>
      <Paged items={section.checks} size={size} noun="Check" className="px-4 py-1">
        {(page: CheckResult[]) => (
          <ul className="divide-y divide-zinc-800">
            {page.map((check) => (
              <li key={check.id} data-check={check.id} className="flex flex-col gap-0.5 py-2">
                <div className="flex min-w-0 items-center gap-2">
                  <StatusIcon status={check.status} />
                  <FullText stop="cut" text={check.label} className="text-sm" />
                </div>
                <FullText stop="cut" text={check.detail} className={`ml-6 text-xs mono ${DETAIL_TONE[check.status]}`} />
                {check.hint && <FullText stop="cut" lines={2} text={check.hint} className="ml-6 text-[11px] leading-4 text-zinc-500" />}
              </li>
            ))}
          </ul>
        )}
      </Paged>
    </Column>
  );
}

/** This computer's processor, GPU, operating system and memory, with the GPU carve-out where the
 *  system reserves one. */
export function SystemSection(props: { hardware: HardwareInfo | null; engine?: "mlx" | "llamacpp"; error?: string | null }): JSX.Element {
  const { hardware, engine, error } = props;
  const line = (text: string) => <FullText stop="cut" lines={2} text={text} />;
  return (
    <Column title="System">
      <div className="space-y-1 px-4 py-3 text-xs text-zinc-400 mono">
        {error ? (
          <div role="alert" className="text-rose-400"><FullText lines={4} text={`Hardware detection failed: ${error}`} /></div>
        ) : hardware ? (
          <>
            {line(`${engine === "mlx" ? "Chip" : "CPU"}: ${hardware.cpu_name}`)}
            {engine === "llamacpp" && line(`GPU: ${hardware.gpu_name ?? "not detected"}`)}
            {line(`${hardware.os_name}: ${hardware.os_version}`)}
            {line(`Memory: ${hardware.used_memory_gb} used / ${hardware.free_memory_gb} free / ${hardware.total_memory_gb} total (GB)`)}
            {hardware.gpu_carveout_gb !== null
              && line(`${hardware.system_memory_gb} GB system RAM + ${hardware.gpu_carveout_gb} GB GPU carve-out`)}
          </>
        ) : (
          <div className="text-zinc-600">Loading...</div>
        )}
      </div>
    </Column>
  );
}

const SUMMARY_STYLE: Record<CheckStatus, { bg: string; text: string; title: string }> = {
  pass: { bg: "bg-cyan-900/10 border-cyan-800/40", text: "text-cyan-300", title: "ion is healthy" },
  warn: { bg: "bg-orange-500/5 border-orange-500/30", text: "text-orange-300", title: "Minor issues — ion will still work" },
  fail: { bg: "bg-rose-500/5 border-rose-500/30", text: "text-rose-300", title: "Attention required" },
};

export function Doctor() {
  const [report, setReport] = useState<DoctorReport | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [lastRunAt, setLastRunAt] = useState<Date | null>(null);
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
      .catch((e) => setHardwareError(formatError(e, "ion could not read this computer's hardware.")));
  };

  const runChecks = async () => {
    setLoading(true);
    setError(null);
    try {
      const r = await api.runDoctorChecks();
      setReport(r);
      setLastRunAt(new Date());
    } catch (e) {
      setError(formatError(e, "ion could not run Doctor. Try again."));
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
  const summaryStyle = overallStatus ? SUMMARY_STYLE[overallStatus] : null;

  return (
    <div className="flex h-full min-h-0 w-full min-w-0 flex-col px-8 py-6 short:py-3">
      <div className="mb-4 shrink-0 short:mb-2 short:flex short:items-baseline short:gap-3">
        <h1 className="text-2xl font-semibold tracking-tight">Doctor</h1>
        <p className="text-xs text-zinc-500 mt-1 short:mt-0">
          System health checks for ion's 5 journey checkpoints
        </p>
      </div>

      <div data-doctor-summary
        className={`mb-3 flex shrink-0 items-center gap-3 rounded-xl border p-3 short:mb-2 short:p-2 ${summaryStyle?.bg ?? "bg-zinc-800/40 border-zinc-800"}`}>
        {overallStatus && <StatusIcon status={overallStatus} />}
        <div className="min-w-0 flex-1">
          {summaryStyle && report ? (
            <>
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
            </>
          ) : !error && (
            <div className="text-sm text-zinc-400">Running checks...</div>
          )}
          {error && (
            <div role="alert" className="text-xs text-rose-400"><FullText lines={2} text={error} /></div>
          )}
        </div>
        {lastRunAt && (
          <div className="shrink-0 text-[10px] text-zinc-500 mono">
            Last run {lastRunAt.toTimeString().slice(0, 8)}
          </div>
        )}
        <button
          onClick={() => {
            void runChecks();
            readHardware();
          }}
          disabled={loading}
          className="shrink-0 px-4 py-2 short:py-1 text-sm bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 rounded-lg border border-zinc-700 flex items-center gap-2"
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

      <div data-doctor-grid className="grid min-h-0 flex-1 gap-3 short:gap-2"
        style={{ gridTemplateColumns: "repeat(auto-fit, minmax(240px, 1fr))", gridAutoRows: "minmax(0, 1fr)" }}>
        {report?.sections.map((section, i) => <SectionColumn key={section.title} section={section} index={i} />)}
        <SystemSection hardware={hardware} engine={engine} error={hardwareError} />
      </div>
    </div>
  );
}

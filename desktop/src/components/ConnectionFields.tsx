import type { ReactNode } from "react";
import type { RecordedPreset } from "../api/tauri";
import { FieldRow } from "./FieldRow";
import { IntField, PORT } from "./IntField";
import { FullText } from "./ui/FullText";
import { ValueOrigin } from "./ValueOrigin";

interface Props {
  host: string;
  port: number;
  onChange: (patch: { host: string } | { port: number }) => void;
  onValidity: (name: string, valid: boolean) => void;
  /** The Port input's id, which its owner focuses it by. */
  portId: string;
  disabled?: boolean;
  /** Launch check findings by field name. */
  marks: Record<string, string>;
  /** How the marks are drawn (IntField). */
  tone?: "error" | "note";
  preset?: RecordedPreset | null;
  sourcePending?: boolean;
  presetSelected?: boolean;
  /** Further rows about what clients connect to. */
  children?: ReactNode;
}

/** Where a configuration's server listens, one row a field like the engine's options below it, but
 *  never two on a line: the host decides who can reach the server, so its value has to stay readable
 *  beside a mark. Both are always set, so neither row has a Reset. */
export function ConnectionFields({ host, port, onChange, onValidity, portId, disabled, marks, tone = "error", preset, sourcePending, presetSelected, children }: Props) {
  const hostMarked = !!marks.host && tone === "error";
  // A mark that is a note stands between the value and the override source: the row then gives the
  // value and the mark more of the line, so any IPv4 address fits at the panel's narrowest.
  const noted = (mark: string | undefined) => !!mark && tone === "note";
  const origin = (field: "host" | "port") => <ValueOrigin field={field} configured preset={preset} pending={sourcePending} presetSelected={presetSelected} />;
  return (
    <div className="grid gap-y-1 short:gap-y-px">
      <FieldRow label="Host" htmlFor="top-card-host" help="The address the server listens on. 127.0.0.1 can be reached from this computer only." meta={origin("host")} wide={noted(marks.host)}>
        <input
          id="top-card-host"
          type="text"
          value={host}
          title={host}
          onChange={(e) => onChange({ host: e.target.value })}
          disabled={disabled}
          aria-invalid={hostMarked}
          className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 short:py-1 text-xs mono disabled:opacity-50 ${hostMarked ? "border-rose-500/50" : "border-zinc-800"}`}
        />
        {marks.host && (
          <div data-field-alert={hostMarked || undefined} className={hostMarked ? "text-rose-400" : "text-zinc-400"}>
            <FullText text={marks.host} stop="cut" />
          </div>
        )}
      </FieldRow>
      <FieldRow label="Port" htmlFor={portId} help="The port the server listens on, from 1 to 65535. Clients use it in the server's address." meta={origin("port")} wide={noted(marks.port)}>
        <IntField
          id={portId}
          name="port"
          bounds={PORT}
          value={port}
          onChange={(next) => { if (next !== null) onChange({ port: next }); }}
          onValidity={onValidity}
          disabled={disabled}
          mark={marks.port}
          tone={tone}
          clamp
        />
      </FieldRow>
      {children}
    </div>
  );
}

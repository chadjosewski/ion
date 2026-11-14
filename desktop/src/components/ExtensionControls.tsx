import { useEffect, useState } from "react";
import { api, type ControlDescriptor, type ControlGroup, type ExtensionValues } from "../api/tauri";
import { controlValue, withControlValue } from "../lib/extensionControls";
import { PROVENANCE_LABEL } from "../lib/launchPolicy";
import { IntField } from "./IntField";

const INPUT = "w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono disabled:opacity-50";

interface ViewProps {
  groups: ControlGroup[];
  values: ExtensionValues | undefined;
  onChange: (next: ExtensionValues) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
}

interface ControlProps {
  id: string;
  extensionId: string;
  control: ControlDescriptor;
  value: unknown;
  onValue: (value: unknown) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
}

function Control({ id, extensionId, control, value, onValue, onValidity, disabled }: ControlProps) {
  const { kind } = control;
  const name = `ext:${extensionId}/${control.key}`;
  const described = control.help ? `${id}-help` : undefined;
  const placeholder = control.default == null ? undefined : String(control.default);
  const [outOfRange, setOutOfRange] = useState(false);
  useEffect(() => {
    if (!outOfRange) return;
    onValidity(name, false);
    return () => onValidity(name, true);
  }, [outOfRange, name, onValidity]);

  switch (kind.type) {
    case "integer":
      return (
        <IntField
          name={name}
          bounds={{ min: kind.min, max: kind.max }}
          value={typeof value === "number" ? value : null}
          placeholder={placeholder}
          onChange={onValue}
          onValidity={onValidity}
          disabled={disabled}
          id={id}
          describedBy={described}
        />
      );
    case "number": {
      const bad = outOfRange;
      return (
        <input
          id={id}
          type="number"
          step="any"
          min={kind.min}
          max={kind.max}
          value={typeof value === "number" ? value : ""}
          placeholder={placeholder}
          aria-describedby={described}
          aria-invalid={bad}
          disabled={disabled}
          onInput={(e) => {
            const text = e.currentTarget.value;
            if (text.trim() === "") {
              setOutOfRange(false);
              onValue(null);
              return;
            }
            const n = Number(text);
            const ok = Number.isFinite(n) && n >= kind.min && n <= kind.max;
            setOutOfRange(!ok);
            if (ok) onValue(n);
          }}
          className={`${INPUT} ${bad ? "border-rose-500/50" : ""}`}
        />
      );
    }
    case "toggle":
      return (
        <input
          id={id}
          type="checkbox"
          checked={typeof value === "boolean" ? value : control.default === true}
          aria-describedby={described}
          disabled={disabled}
          onChange={(e) => onValue(e.currentTarget.checked)}
        />
      );
    case "choice":
      return (
        <select
          id={id}
          value={typeof value === "string" ? value : ""}
          aria-describedby={described}
          disabled={disabled}
          onChange={(e) => onValue(e.currentTarget.value === "" ? null : e.currentTarget.value)}
          className={INPUT}
        >
          <option value="">{control.default == null ? "" : String(control.default)}</option>
          {kind.options.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
      );
    case "text":
      return (
        <input
          id={id}
          type="text"
          maxLength={kind.max_len}
          value={typeof value === "string" ? value : ""}
          placeholder={placeholder}
          aria-describedby={described}
          disabled={disabled}
          onChange={(e) => onValue(e.currentTarget.value === "" ? null : e.currentTarget.value)}
          className={INPUT}
        />
      );
  }
}

/** The controls the launch policy extensions declare, one group per extension.
 *  Renders nothing without groups. */
export function ExtensionControlsView({ groups, values, onChange, onValidity, disabled }: ViewProps) {
  if (groups.length === 0) return null;
  return (
    <>
      {groups.map((group) => (
        <div key={group.extension_id} className="pt-3 border-t border-zinc-800/60 space-y-3">
          <div className="text-[11px] uppercase tracking-wider text-zinc-500">{group.extension_id}</div>
          {group.problem && <div className="text-[11px] text-rose-400">{group.problem}</div>}
          <div className="grid grid-cols-3 gap-3">
            {group.controls.map((control) => {
              const id = `ext-${group.extension_id}-${control.key}`;
              return (
                <div key={control.key}>
                  <label htmlFor={id} className="text-[11px] text-zinc-400 block mb-1.5">
                    {control.label}
                    {control.provenance && ` (${PROVENANCE_LABEL[control.provenance]})`}
                    <span className="ml-2 text-[10px] text-zinc-600">
                      {control.restart === "needs_restart" ? "needs restart" : "next request"}
                    </span>
                  </label>
                  <Control
                    id={id}
                    extensionId={group.extension_id}
                    control={control}
                    value={controlValue(values, group.extension_id, control.key)}
                    onValue={(v) => onChange(withControlValue(values, group.extension_id, control.key, v))}
                    onValidity={onValidity}
                    disabled={disabled}
                  />
                  {control.help && (
                    <div id={`${id}-help`} className="text-[10px] text-zinc-600 mt-1">
                      {control.help}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      ))}
    </>
  );
}

/** Loads the declared controls once and renders them. */
export function ExtensionControls({
  scope,
  ...rest
}: { scope: "launch" | "settings" } & Omit<ViewProps, "groups">) {
  const [groups, setGroups] = useState<ControlGroup[]>([]);
  useEffect(() => {
    api.listControls(scope).then(setGroups).catch(() => {});
  }, [scope]);
  return <ExtensionControlsView groups={groups} {...rest} />;
}

import { useEffect, useState } from "react";
import { type ControlDescriptor, type ControlGroup, type ControlScope, type ExtensionValues } from "../api/tauri";
import { controlValue, loadControls, numberInputError, withControlValue } from "../lib/extensionControls";
import { PROVENANCE_LABEL } from "../lib/launchPolicy";
import { useShortWindow } from "../lib/shortWindow";
import { IntField } from "./IntField";
import { FullText } from "./ui/FullText";

const INPUT = "w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 short:py-1 text-xs mono disabled:opacity-50";
const MARKED = `${INPUT} border-rose-500/50`;
const MESSAGE = "text-[10px] text-rose-400 mt-1 short:mt-0.5";
/** A finding of a decision that does not refuse for good: neutral, never an error. */
const NOTE = "text-[10px] text-zinc-400 mt-1 short:mt-0.5";

interface ViewProps {
  groups: ControlGroup[];
  values: ExtensionValues | undefined;
  onChange: (next: ExtensionValues) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
  /** Launch check findings by field (fieldMarks); a control's is under extensions/<extension id>/<key>. */
  marks?: Record<string, string>;
  /** How the marks are drawn: "error" (the default) in rose, "note" as neutral text (IntField). */
  tone?: "error" | "note";
  /** For a place with a fixed height (Home's Fit check): one row of controls at a time, with a
   *  picker naming which of how many show, and each text held to a line or two (to one in a short
   *  window, where the picker alone names the extension). */
  bounded?: boolean;
  /** The `onValidity` names of the controls whose values are invalid: a bounded view's picker marks
   *  the row holding one. */
  invalid?: ReadonlySet<string>;
}

/** How many controls a bounded view shows at a time: one row of three. */
const CONTROLS_SHOWN = 3;

interface ControlProps {
  id: string;
  extensionId: string;
  control: ControlDescriptor;
  value: unknown;
  onValue: (value: unknown) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
  /** A launch check finding on this control. */
  mark?: string;
  tone: "error" | "note";
}

interface NumberProps {
  id: string;
  name: string;
  min: number;
  max: number;
  value: number | null;
  placeholder?: string;
  describedBy?: string;
  /** A launch check finding; shown when the control has no error of its own. */
  mark?: string;
  tone: "error" | "note";
  onValue: (value: number | null) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
}

/** A decimal input that keeps what was typed (like IntField), passes on only
 *  values within min..max and says under the field why anything else is refused. */
function NumberControl({ id, name, min, max, value, placeholder, describedBy, mark, tone, onValue, onValidity, disabled }: NumberProps) {
  const [text, setText] = useState(() => (value === null ? "" : String(value)));
  // The input reports "" for text it cannot read; validity.badInput tells that from a blank.
  const [badInput, setBadInput] = useState(false);
  const [shown, setShown] = useState(value);
  // A value set elsewhere (a preset switch, a resync) replaces the text.
  if (value !== shown) {
    setShown(value);
    if (value !== (text.trim() === "" ? null : Number(text))) {
      setText(value === null ? "" : String(value));
      setBadInput(false);
    }
  }
  const error = numberInputError(text, badInput, min, max);
  const invalid = error !== null;
  useEffect(() => {
    if (!invalid) return;
    onValidity(name, false);
    return () => onValidity(name, true);
  }, [invalid, name, onValidity]);

  const message = error ?? (mark || null);
  const marked = invalid || (!!mark && tone === "error");
  const messageId = `${id}-message`;
  const described = [describedBy, message !== null ? messageId : undefined].filter(Boolean).join(" ") || undefined;
  return (
    <>
      <input
        id={id}
        type="number"
        step="any"
        min={min}
        max={max}
        value={text}
        placeholder={placeholder}
        aria-describedby={described}
        aria-invalid={marked}
        disabled={disabled}
        onInput={(e) => {
          const input = e.currentTarget;
          const bad = input.validity.badInput;
          const next = input.value;
          setText(next);
          setBadInput(bad);
          if (numberInputError(next, bad, min, max) === null) onValue(next.trim() === "" ? null : Number(next));
        }}
        className={marked ? MARKED : INPUT}
      />
      {message !== null && (
        <div id={messageId} className={marked ? MESSAGE : NOTE}>
          {message}
        </div>
      )}
    </>
  );
}

/** A control's name in `onValidity`. */
function controlName(extensionId: string, key: string): string {
  return `ext:${extensionId}/${key}`;
}

function Control({ id, extensionId, control, value, onValue, onValidity, disabled, mark, tone }: ControlProps) {
  const { kind } = control;
  const name = controlName(extensionId, control.key);
  const help = control.help ? `${id}-help` : undefined;
  const placeholder = control.default == null ? undefined : String(control.default);
  // The integer and number fields show a finding themselves; the other kinds show it here.
  const markId = mark ? `${id}-message` : undefined;
  const described = [help, markId].filter(Boolean).join(" ") || undefined;
  // A note marks nothing invalid: only a refusal that is not transient does.
  const invalid = !!mark && tone === "error";
  const marked = mark ? (
    <div id={markId} className={invalid ? MESSAGE : NOTE}>
      {mark}
    </div>
  ) : null;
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
          mark={mark}
          tone={tone}
          id={id}
          describedBy={help}
        />
      );
    case "number":
      return (
        <NumberControl
          id={id}
          name={name}
          min={kind.min}
          max={kind.max}
          value={typeof value === "number" ? value : null}
          placeholder={placeholder}
          describedBy={help}
          mark={mark}
          tone={tone}
          onValue={onValue}
          onValidity={onValidity}
          disabled={disabled}
        />
      );
    case "toggle":
      return (
        <>
          <input
            id={id}
            type="checkbox"
            checked={typeof value === "boolean" ? value : control.default === true}
            aria-describedby={described}
            aria-invalid={invalid}
            disabled={disabled}
            onChange={(e) => onValue(e.currentTarget.checked)}
            className={invalid ? "outline outline-1 outline-rose-500/50" : undefined}
          />
          {typeof value === "boolean" && (
            <button type="button" disabled={disabled} onClick={() => onValue(null)}
              aria-label={`Use default for ${control.label}`}
              className="ml-2 text-[11px] text-sky-400 disabled:opacity-50">
              Use default
            </button>
          )}
          {marked}
        </>
      );
    case "choice":
      return (
        <>
          <select
            id={id}
            value={typeof value === "string" ? value : ""}
            aria-describedby={described}
            aria-invalid={invalid}
            disabled={disabled}
            onChange={(e) => onValue(e.currentTarget.value === "" ? null : e.currentTarget.value)}
            className={invalid ? MARKED : INPUT}
          >
            <option value="">{control.default == null ? "" : (kind.options.find((o) => o.value === control.default)?.label ?? String(control.default))}</option>
            {kind.options.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
          {marked}
        </>
      );
    case "text":
      return (
        <>
          <input
            id={id}
            type="text"
            maxLength={kind.max_len}
            value={typeof value === "string" ? value : ""}
            placeholder={placeholder}
            aria-describedby={described}
            aria-invalid={invalid}
            disabled={disabled}
            onChange={(e) => onValue(e.currentTarget.value === "" ? null : e.currentTarget.value)}
            className={invalid ? MARKED : INPUT}
          />
          {marked}
        </>
      );
  }
}

/** The controls the launch policy extensions declare, one group per extension.
 *  Renders nothing without groups. `bounded`: one row of a group's controls at a time; the rows not
 *  shown stay mounted, hidden, so what was typed in them and their validity stay, and the picker
 *  marks a row that holds a launch check finding. */
export function ExtensionControlsView({ groups, values, onChange, onValidity, disabled, marks, tone = "error", bounded = false, invalid }: ViewProps) {
  const [chosen, setChosen] = useState(0);
  const short = useShortWindow();
  if (groups.length === 0) return null;
  const markOf = (group: ControlGroup, control: ControlDescriptor) => marks?.[`extensions/${group.extension_id}/${control.key}`];
  const cell = (group: ControlGroup, control: ControlDescriptor) => {
    const id = `ext-${group.extension_id}-${control.key}`;
    const restart = control.restart === "needs_restart" ? "needs restart" : "next request";
    const label = `${control.label}${control.provenance ? ` (${PROVENANCE_LABEL[control.provenance]})` : ""}`;
    return (
      // Bounded: a finding or an error under the control is one line; the decision's panel has it whole.
      <div key={control.key} className={bounded ? "min-w-0 [&_[id$='-message']]:truncate" : undefined}>
        <label htmlFor={id} title={bounded ? `${label} · ${restart}` : undefined} className={`text-[11px] text-zinc-400 block mb-1.5 short:mb-0.5 ${bounded ? "truncate" : ""}`}>
          {label}
          <span className="ml-2 text-[10px] text-zinc-600">{restart}</span>
        </label>
        <Control
          id={id}
          extensionId={group.extension_id}
          control={control}
          value={controlValue(values, group.extension_id, control.key)}
          onValue={(v) => onChange(withControlValue(values, group.extension_id, control.key, v))}
          onValidity={onValidity}
          disabled={disabled}
          mark={markOf(group, control)}
          tone={tone}
        />
        {control.help && (
          <div id={`${id}-help`} className="text-[10px] text-zinc-600 mt-1 short:mt-0.5">
            {bounded ? <FullText lines={short ? 1 : 2} text={control.help} /> : control.help}
          </div>
        )}
      </div>
    );
  };
  if (bounded) {
    const rows = groups.flatMap((group) => {
      const count = Math.max(1, Math.ceil(group.controls.length / CONTROLS_SHOWN));
      return Array.from({ length: count }, (_, i) => ({ group, first: i * CONTROLS_SHOWN, controls: group.controls.slice(i * CONTROLS_SHOWN, (i + 1) * CONTROLS_SHOWN) }));
    });
    const at = Math.min(chosen, rows.length - 1);
    const option = (row: (typeof rows)[number]): string => {
      const last = row.first + row.controls.length;
      const range = row.controls.length === 0 ? "no controls" : row.controls.length === 1 ? `Control ${last} of ${row.group.controls.length}` : `Controls ${row.first + 1}–${last} of ${row.group.controls.length}`;
      const marked = row.controls.some((control) => markOf(row.group, control)) ? " · marked" : "";
      const bad = row.controls.some((control) => invalid?.has(controlName(row.group.extension_id, control.key))) ? " · invalid value" : "";
      return `${range}: ${row.group.extension_id}${marked}${bad}`;
    };
    return (
      <div data-control-rows className="min-w-0 space-y-1">
        {rows.length > 1 && (
          <select aria-label="Controls shown" value={at} onChange={(e) => setChosen(Number(e.currentTarget.value))}
            className="block max-w-full truncate rounded border border-zinc-700 bg-zinc-900 px-2 py-0.5 text-xs text-zinc-300">
            {rows.map((row, i) => <option key={i} value={i}>{option(row)}</option>)}
          </select>
        )}
        {rows.map((row, i) => (
          <div key={`${row.group.extension_id}:${row.first}`} hidden={i !== at} role="group" aria-label={row.group.extension_id} className="space-y-2 short:space-y-1">
            {!(short && rows.length > 1) && <div className="truncate text-[11px] uppercase tracking-wider text-zinc-500">{row.group.extension_id}</div>}
            {row.group.problem && <div role="alert" className="text-[11px] text-rose-400"><FullText lines={short ? 1 : 2} text={row.group.problem} /></div>}
            <div className="grid grid-cols-3 gap-3">{row.controls.map((control) => cell(row.group, control))}</div>
          </div>
        ))}
      </div>
    );
  }
  return (
    <>
      {groups.map((group) => (
        <div key={group.extension_id} role="group" aria-label={group.extension_id} className="pt-3 border-t border-zinc-800/60 space-y-3">
          <div className="text-[11px] uppercase tracking-wider text-zinc-500">{group.extension_id}</div>
          {group.problem && <div role="alert" className="text-[11px] text-rose-400">{group.problem}</div>}
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
            {group.controls.map((control) => cell(group, control))}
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
}: { scope: ControlScope } & Omit<ViewProps, "groups">) {
  const [groups, setGroups] = useState<ControlGroup[]>([]);
  useEffect(() => {
    let cancelled = false;
    loadControls(scope).then((next) => { if (!cancelled) setGroups(next); });
    return () => { cancelled = true; };
  }, [scope]);
  return <ExtensionControlsView groups={groups} {...rest} />;
}

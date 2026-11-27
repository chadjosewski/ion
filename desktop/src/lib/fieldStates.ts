import type { AppliedProposal, HerdDefaults, LaunchPolicyFeatures, LaunchRecord } from "../api/tauri";
import { PROVENANCE_LABEL } from "./launchPolicy";

/** How a launch field's value came about, as the desktop words it. A user value keeps its
 *  provenance label (PROVENANCE_LABEL); these are the other states. */
export const HERD_DEFAULT_LABEL = "Herd default";
export const CHOSEN_LABEL = "Chosen by a launch policy extension";
export const ENGINE_SELECTED = "Engine-selected at startup";

/** The longest reason a proposal may give, as Herd checks it. */
const MAX_REASON = 300;

/** `reason` as one line of at most 300 characters: line breaks and other control characters
 *  become spaces. Herd already refuses longer or multi-line reasons; this keeps the page safe
 *  against an older or foreign answer. */
export function reasonLine(reason: string): string {
  const hidden = (code: number) => code < 0x20 || (code >= 0x7f && code <= 0x9f) || code === 0x2028 || code === 0x2029;
  const line = Array.from(reason, (c) => (hidden(c.codePointAt(0) ?? 0) ? " " : c)).join("").replace(/\s+/g, " ").trim();
  const chars = Array.from(line);
  return chars.length <= MAX_REASON ? line : `${chars.slice(0, MAX_REASON - 1).join("")}…`;
}

/** The mark a field shows for a value an extension chose: the value, then its reason. */
export function proposalText(proposal: AppliedProposal): string {
  const value = proposal.values.length > 0 ? proposal.values.join(" ") : proposal.option;
  const reason = reasonLine(proposal.reason);
  return `${CHOSEN_LABEL}: ${value}${reason ? ` — ${reason}` : ""}`;
}

/** The chosen-value mark of each launch field an applied proposal sets. */
export function proposalHints(applied: AppliedProposal[] | undefined): Record<string, string> {
  const hints: Record<string, string> = {};
  for (const proposal of applied ?? []) {
    if (proposal.field && !(proposal.field in hints)) hints[proposal.field] = proposalText(proposal);
  }
  return hints;
}

/** The value an applied proposal gives `field`, when one does. */
export function proposedValue(applied: AppliedProposal[] | undefined, field: string): string | null {
  const proposal = (applied ?? []).find((p) => p.field === field);
  return proposal ? proposal.values.join(" ") : null;
}

/** Herd-default marks, Keep and the notice appear only when a registered advisor may replace
 *  Herd defaults. Without one, Herd keeps its record silently: launches are unchanged. */
export function showsHerdDefaults(features: LaunchPolicyFeatures | null | undefined): boolean {
  return features?.replaces_herd_defaults === true;
}

/** Whether to show the one-time notice that Herd recorded its defaults. */
export function showsDefaultsNotice(defaults: HerdDefaults | null | undefined,
  features: LaunchPolicyFeatures | null | undefined): boolean {
  return showsHerdDefaults(features) && defaults?.notice === true;
}

export type HerdDefaultState =
  /** The field holds Herd's shipped value: Keep makes it the user's. */
  | { kind: "herd_default"; value: number }
  /** The field holds the user's value: Use Herd default restores the shipped one. */
  | { kind: "user"; shipped: number };

/** A Settings launch default's Herd-default state, for its value as the form shows it; null
 *  when nothing is shown: no advisor may replace defaults, or the field has none here. */
export function herdDefaultState(field: string, value: number | null | undefined,
  defaults: HerdDefaults | null | undefined,
  features: LaunchPolicyFeatures | null | undefined): HerdDefaultState | null {
  if (!showsHerdDefaults(features) || !defaults) return null;
  const shipped = defaults.shipped[field];
  if (typeof shipped !== "number") return null;
  const marked = defaults.fields[field];
  if (typeof marked === "number" && value === marked) return { kind: "herd_default", value: marked };
  return { kind: "user", shipped };
}

/** The note under a launch form's blank fields. */
export function blankFieldsNote(base: string, features: LaunchPolicyFeatures | null | undefined): string {
  return showsHerdDefaults(features)
    ? `${base} A launch policy extension may choose a value in place of a Herd default.`
    : base;
}

/** Whether a launch form shows the restart preview while Herd runs a server: only when a
 *  registered provider checks launches. Home does not call it: its top card is checked as a
 *  replacement in free Herd too. */
export function showsRestartPreview(features: LaunchPolicyFeatures | null | undefined): boolean {
  return features?.checks_launches === true;
}

/** What a restart would change: the argument groups whose words differ between the running
 *  launch and the one a check with the running server replaced would start, each shown as
 *  "<source>: <words>". Groups are compared by their words alone, since the engine sees only
 *  those: the same words from another source (a kept Herd default now from Settings) are the
 *  same launch. Null when either record is unknown. */
export function restartDiff(running: LaunchRecord | null | undefined, preview: LaunchRecord | null | undefined):
  { same: boolean; added: string[]; removed: string[] } | null {
  if (!running || !preview) return null;
  const entries = (record: LaunchRecord) => [
    { words: `\u0000program\u0000${record.program}`, line: `Program: ${record.program}` },
    ...record.args.map((g) => ({ words: g.words.join("\u0000"), line: `${PROVENANCE_LABEL[g.provenance] ?? g.provenance}: ${g.words.join(" ")}` })),
  ];
  const before = entries(running);
  const after = entries(preview);
  const has = (list: { words: string }[], words: string) => list.some((entry) => entry.words === words);
  const added = after.filter((entry) => !has(before, entry.words)).map((entry) => entry.line);
  const removed = before.filter((entry) => !has(after, entry.words)).map((entry) => entry.line);
  return { same: added.length === 0 && removed.length === 0, added, removed };
}

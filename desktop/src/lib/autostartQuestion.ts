import type { AutostartChoice, AutostartQuestion } from "../api/tauri";

/** The choice the question starts on: the default when it can take over, the only one there is, or
 *  null while the user has to pick a preset or removal. */
export function firstChoice(q: AutostartQuestion): AutostartChoice | null {
  if (q.autostart !== "bound") return { choice: "leave" };
  if (q.default_id !== null) return { choice: "rebind", preset_id: q.default_id };
  return q.presets.length > 0 ? null : { choice: "remove" };
}

/** `choice` when the question `q`, read again, still offers it; else its first choice. */
export function keptChoice(q: AutostartQuestion, choice: AutostartChoice | null): AutostartChoice | null {
  const offered = q.autostart === "bound" && (choice?.choice === "remove"
    || (choice?.choice === "rebind" && q.presets.some((p) => p.id === choice.preset_id)));
  return offered ? choice : firstChoice(q);
}

/** The button that acts on `choice`; `act` is "delete" or "clear". */
export function actLabel(q: AutostartQuestion, choice: AutostartChoice | null, act: "delete" | "clear"): string {
  if (choice?.choice === "rebind") return `Re-bind and ${act}`;
  if (choice?.choice === "remove") return q.running ? `Stop server, remove and ${act}` : `Remove auto-start and ${act}`;
  const alone = `${act[0].toUpperCase()}${act.slice(1)}`;
  return q.autostart === "unknown" ? `${alone} anyway` : alone;
}

/** What happens to auto-start with `choice` before `what` (the preset's name, or "these presets")
 *  is deleted. What cannot be seen from the choice and the button comes first: the line may be cut. */
export function questionText(q: AutostartQuestion, choice: AutostartChoice | null, what: string): string {
  if (q.autostart === "unknown") {
    return `ion cannot tell whether auto-start starts ${what}. ${q.reason ?? ""} If it does, it will not start a server once ${what} ${what === "these presets" ? "are" : "is"} deleted.`;
  }
  if (q.autostart === "unbound") return `Auto-start does not start ${what} now. It stays as it is.`;
  const now = `it starts ${q.preset_name ?? what} at sign-in now.`;
  if (choice?.choice === "rebind") {
    const name = q.presets.find((p) => p.id === choice.preset_id)?.name ?? "";
    return `${q.running ? "Stop its server in Settings first. " : ""}${q.becomes_default ? "Also becomes the default. " : ""}Auto-start is first re-bound to ${name}: ${now}`;
  }
  if (choice?.choice === "remove") return `${q.running ? "Stops its running server. " : ""}Auto-start is removed first: ${now}`;
  return `Choose what auto-start does instead: ${now}`;
}

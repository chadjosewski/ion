import type { AutostartChoice, AutostartQuestion } from "../api/tauri";

/** The choice the question starts on: the default when it can take over, the only one there is, or
 *  null while the user has to pick a preset or removal. */
export function firstChoice(q: AutostartQuestion): AutostartChoice | null {
  if (q.autostart !== "bound") return { choice: "leave" };
  if (q.default_id !== null) return { choice: "rebind", preset_id: q.default_id };
  return q.presets.length > 0 ? null : { choice: "remove" };
}

/** What the delete does to auto-start with `choice`, before `act` ("Delete", "Clearing") removes
 *  `what`: the preset's name, or "these presets". */
export function questionText(q: AutostartQuestion, choice: AutostartChoice | null, act: string, what: string): string {
  if (q.autostart === "unknown") {
    return `ion cannot tell whether auto-start starts ${what}. ${q.reason ?? ""} If it does, it will not start a server once ${what} ${what === "these presets" ? "are" : "is"} deleted.`;
  }
  if (q.autostart === "unbound") return `Auto-start has changed and no longer starts ${what}. ${act} leaves it as it is.`;
  const starts = `Auto-start starts ${q.preset_name ?? what} at sign-in.`;
  if (choice === null) return `${starts} Choose what it does instead.`;
  if (choice.choice === "rebind") {
    const name = q.presets.find((p) => p.id === choice.preset_id)?.name ?? "";
    return `${starts} ${act} first re-binds it to ${name}${q.becomes_default ? ", which also becomes the default" : ""}.${q.running ? " Its server is running: stop it in Settings first." : ""}`;
  }
  return `${starts} ${act} first removes auto-start${q.running ? " and stops its server, which is running" : ""}.`;
}

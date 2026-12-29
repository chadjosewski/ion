import type { ConfirmStatus, OptionsQuestion } from "../api/tauri";

/** Mirrors Rust's loopback predicate; never resolves host names through DNS. */
export function isLoopbackHost(host: string): boolean {
  if (/\s/.test(host)) return false;
  if (host.toLowerCase() === "localhost") return true;
  const ipv4 = host.split(".");
  if (ipv4.length === 4 && ipv4.every((part) => /^(0|[1-9]\d{0,2})$/.test(part) && Number(part) <= 255)) {
    return Number(ipv4[0]) === 127;
  }

  const value = host.startsWith("[") && host.endsWith("]") ? host.slice(1, -1) : host;
  if (!/^[\da-f:]+$/i.test(value) || !value.includes(":")) return false;
  const halves = value.split("::");
  if (halves.length > 2) return false;
  const left = halves[0] ? halves[0].split(":") : [];
  const right = halves.length === 2 && halves[1] ? halves[1].split(":") : [];
  if (![...left, ...right].every((part) => /^[\da-f]{1,4}$/i.test(part))) return false;
  const count = left.length + right.length;
  if (halves.length === 1 ? count !== 8 : count >= 8) return false;
  const groups = halves.length === 2
    ? [...left, ...Array<string>(8 - count).fill("0"), ...right]
    : left;
  return groups.slice(0, 7).every((part) => Number.parseInt(part, 16) === 0)
    && Number.parseInt(groups[7], 16) === 1;
}

/** Whether a start, a save or a new default waits on the user: on network access, on options with
 *  which a model or a client can act on this computer, or on both. */
export function isConfirmation(value: unknown): value is ConfirmStatus {
  return typeof value === "object" && value !== null && "status" in value && !("id" in value)
    && (value.status === "confirm_nonloopback" || value.status === "confirm_options");
}

/** The question about options in `status`; null when it is about network access alone. */
export function optionsQuestion(status: ConfirmStatus): OptionsQuestion | null {
  return status.status === "confirm_options" ? { network: status.network, host: status.host, options: status.options } : null;
}

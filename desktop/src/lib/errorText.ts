/** The text to show for a caught error: an Error's message, a non-empty string as it is, else
 *  `fallback`. Never `String(e)`, which would show "[object Object]" for other values. */
export function errorText(e: unknown, fallback: string): string {
  return e instanceof Error ? e.message : typeof e === "string" && e ? e : fallback;
}

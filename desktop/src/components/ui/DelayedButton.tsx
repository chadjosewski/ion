import { useEffect, useState, type JSX, type RefObject } from "react";

/** How long a second step's button stays disabled after it appears: a double-click or a held key
 *  that answered the first step lands on nothing that acts. */
export const CONFIRM_DELAY_MS = 600;

/** A second step's button that acts: visibly disabled for `CONFIRM_DELAY_MS` after it appears, and
 *  while `disabled`. As it appears it moves focus to the step's Cancel (`cancel`) when focus was on
 *  the step's buttons or was left on the page because the first step's button went away: a keyboard
 *  user keeps their place, and a held Enter only cancels. Focus anywhere else stays where it is. */
export function DelayedButton({ label, onClick, cancel, disabled = false, className }: {
  label: string; onClick(): void; cancel?: RefObject<HTMLButtonElement | null>; disabled?: boolean; className: string;
}): JSX.Element {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    const id = setTimeout(() => setReady(true), CONFIRM_DELAY_MS);
    return () => clearTimeout(id);
  }, []);
  useEffect(() => {
    const target = cancel?.current;
    const active = document.activeElement;
    if (target && (active === null || active === document.body || target.parentElement?.contains(active))) target.focus();
    // Only as the step appears.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const off = !ready || disabled;
  return (
    <button type="button" onClick={onClick} disabled={off} aria-disabled={off || undefined} className={`${className} disabled:cursor-not-allowed`}>
      {label}
    </button>
  );
}

import { useEffect, useState } from "react";
import type { CheckQueue } from "./checkQueue";

/** How often a view of the queue's answers is computed again without a queue change, so a
 *  transient answer turns into Can't check on time. */
const VIEW_TICK_MS = 5000;

/** Renders the caller again on each of the queue's changes and every few seconds. */
export function useQueueTick(queue: CheckQueue): void {
  const [, setTick] = useState(0);
  useEffect(() => queue.subscribe(() => setTick((n) => n + 1)), [queue]);
  useEffect(() => {
    const id = setInterval(() => setTick((n) => n + 1), VIEW_TICK_MS);
    return () => clearInterval(id);
  }, []);
}

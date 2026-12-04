// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { AppErrorBoundary } from "../src/components/AppErrorBoundary";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

it.each([false, true])("preserves a working window and gives recovery guidance for logWindow=%s", async logWindow => {
  const container = document.createElement("div");
  const root = createRoot(container);
  const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
  function Broken(): never { throw new Error("Synthetic technical detail"); }
  try {
    await act(async () => { root.render(<AppErrorBoundary logWindow={logWindow}><p>Working window</p></AppErrorBoundary>); });
    expect(container.textContent).toBe("Working window");
    await act(async () => { root.render(<AppErrorBoundary logWindow={logWindow}><Broken /></AppErrorBoundary>); });
    expect(container.querySelector('[role="alert"]')?.textContent).toContain(logWindow
      ? "Close this log window and reopen it from Herd" : "Quit and reopen Herd");
    if (logWindow) expect(container.textContent).not.toContain("Quit");
    expect(container.textContent).not.toContain("Synthetic technical detail");
    expect(container.textContent).not.toContain("Working window");
    // No automatic reload or remount: a render failure does not restart work.
    await act(async () => { root.render(<AppErrorBoundary logWindow={logWindow}><p>Unexpected retry</p></AppErrorBoundary>); });
    expect(container.textContent).not.toContain("Unexpected retry");
  } finally {
    await act(async () => root.unmount());
    consoleError.mockRestore();
  }
});

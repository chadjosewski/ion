import { Component, type PropsWithChildren } from "react";

/** Render failures need a visible recovery path. Do not automatically remount
 * an application that may still own running work in the backend. */
export class AppErrorBoundary extends Component<PropsWithChildren<{ logWindow?: boolean }>, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  render() {
    if (this.state.failed) {
      return (
        <div role="alert" className="flex min-h-screen items-center justify-center bg-zinc-900 p-8 text-zinc-100">
          <div className="max-w-md space-y-2">
            <h1 className="text-lg font-semibold">Herd could not display this window.</h1>
            <p className="text-sm text-zinc-400">{this.props.logWindow
              ? "Close this log window and reopen it from Herd to try again."
              : "Quit and reopen Herd to try again."}</p>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}

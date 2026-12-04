import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { LogWindow } from "./pages/LogWindow";
import { AppErrorBoundary } from "./components/AppErrorBoundary";
import "./index.css";

// The pop-out log window loads index.html?view=log.
const logWindow = new URLSearchParams(window.location.search).get("view") === "log";

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <AppErrorBoundary logWindow={logWindow}>
      {logWindow ? <LogWindow /> : <App />}
    </AppErrorBoundary>
  </React.StrictMode>
);

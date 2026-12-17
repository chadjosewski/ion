import { formatEndpoint, serverDisplay, useAppStore, type Page } from "../store/appStore";

interface NavItem {
  id: Page;
  label: string;
  icon: React.ReactNode;
}

const NAV: NavItem[] = [
  {
    id: "home",
    label: "Home",
    icon: (
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
        <path d="M3 12l9-9 9 9M5 10v10h14V10" />
      </svg>
    ),
  },
  {
    id: "doctor",
    label: "Doctor",
    icon: (
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
        <path d="M22 12h-4l-3 9L9 3l-3 9H2" />
      </svg>
    ),
  },
  {
    id: "settings",
    label: "Settings",
    icon: (
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
        <circle cx="12" cy="12" r="3" />
        <path d="M19.4 15a1.7 1.7 0 00.3 1.8l.1.1a2 2 0 11-2.8 2.8l-.1-.1a1.7 1.7 0 00-1.8-.3 1.7 1.7 0 00-1 1.5V21a2 2 0 11-4 0v-.1a1.7 1.7 0 00-1.1-1.5 1.7 1.7 0 00-1.8.3l-.1.1a2 2 0 11-2.8-2.8l.1-.1a1.7 1.7 0 00.3-1.8 1.7 1.7 0 00-1.5-1H3a2 2 0 110-4h.1a1.7 1.7 0 001.5-1.1 1.7 1.7 0 00-.3-1.8l-.1-.1a2 2 0 112.8-2.8l.1.1a1.7 1.7 0 001.8.3H9a1.7 1.7 0 001-1.5V3a2 2 0 114 0v.1a1.7 1.7 0 001 1.5 1.7 1.7 0 001.8-.3l.1-.1a2 2 0 112.8 2.8l-.1.1a1.7 1.7 0 00-.3 1.8V9a1.7 1.7 0 001.5 1H21a2 2 0 110 4h-.1a1.7 1.7 0 00-1.5 1z" />
      </svg>
    ),
  },
];

export function Sidebar() {
  const page = useAppStore((s) => s.page);
  const setPage = useAppStore((s) => s.setPage);
  const status = useAppStore((s) => s.serverStatus);
  const server = useAppStore((s) => s.server);
  const platform = useAppStore((s) => s.platform);
  const overlayTitleBar = platform?.os === "macos";

  const dragStyle = { WebkitAppRegion: "drag" } as React.CSSProperties;
  const noDragStyle = { WebkitAppRegion: "no-drag" } as React.CSSProperties;
  // The same phase Home's card shows: Ion's own server starting or stopping is a transition,
  // not stopped.
  const display = serverDisplay(server, status);
  // Ion's own server names its configured endpoint; the status poll can still hold an older one.
  const managed = display === "starting" || display === "ready" || display === "stopping";
  const endpoint = managed && server.config ? formatEndpoint(server.config.host, server.config.port) : status?.endpoint ?? "";

  return (
    <aside className="w-[220px] bg-zinc-950 border-r border-zinc-800 flex flex-col flex-shrink-0">
      {overlayTitleBar && (
        <div data-tauri-drag-region style={dragStyle} className="h-9 w-full shrink-0" />
      )}

      <div style={noDragStyle} className="px-5 py-4 border-b border-zinc-800/50">
        <div className="flex items-center gap-2.5">
          <svg width="26" height="26" viewBox="0 0 24 24" fill="none" className="text-sky-400">
            <path
              d="M8 3.5c-.8 0-1.5.7-1.5 1.5v2c0 .4.2.7.5.9L8 9v3l-2 1v4l-1 1v2h4v-2l2-1 2 1v2h4v-2l-1-1v-4l-2-1V9l1-1.1c.3-.2.5-.5.5-.9V5c0-.8-.7-1.5-1.5-1.5H8z"
              fill="currentColor"
            />
            <circle cx="10" cy="6.5" r=".7" fill="#0a0a0a" />
            <circle cx="14" cy="6.5" r=".7" fill="#0a0a0a" />
          </svg>
          <div>
            <div className="text-[15px] font-semibold tracking-tight">Ion</div>
            <div className="text-[10px] text-zinc-500 -mt-0.5 uppercase tracking-wider">
              Local LLM Manager
            </div>
          </div>
        </div>
      </div>

      <nav style={noDragStyle} className="flex-1 py-3">
        {NAV.map((item) => {
          const active = page === item.id;
          return (
            <button
              key={item.id}
              onClick={() => setPage(item.id)}
              className={`w-full text-left px-5 py-2.5 flex items-center gap-3 text-[13px] transition-colors ${
                active
                  ? "bg-sky-500/10 text-sky-400 border-l-2 border-sky-500"
                  : "text-zinc-300 hover:bg-zinc-900/60 border-l-2 border-transparent"
              }`}
            >
              {item.icon}
              {item.label}
            </button>
          );
        })}
      </nav>

      <div style={noDragStyle} className="px-5 py-4 border-t border-zinc-800/50">
        {display === "starting" || display === "stopping" ? (
          <>
            <div className="flex items-center gap-2 mb-1">
              <span className="w-2.5 h-2.5 rounded-full bg-orange-400 animate-pulse" />
              <span className="text-[11px] text-orange-400 font-medium">
                {display === "starting" ? "Server starting" : "Server stopping"}
              </span>
            </div>
            <div className="mono text-[10px] text-zinc-500">{endpoint}</div>
          </>
        ) : display !== "stopped" ? (
          <>
            <div className="flex items-center gap-2 mb-1">
              <span className="pulse-dot" />
              <span className="text-[11px] text-cyan-400 font-medium">Server running</span>
            </div>
            <div className="mono text-[10px] text-zinc-500">{endpoint}</div>
          </>
        ) : (
          <>
            <div className="flex items-center gap-2 mb-1">
              <span className="w-2.5 h-2.5 rounded-full bg-zinc-700" />
              <span className="text-[11px] text-zinc-500 font-medium">Server stopped</span>
            </div>
            <div className="mono text-[10px] text-zinc-600">Not listening</div>
          </>
        )}
      </div>
    </aside>
  );
}

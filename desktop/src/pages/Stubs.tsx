interface StubProps {
  title: string;
  phase: string;
}

function Stub({ title, phase }: StubProps) {
  return (
    <div className="px-8 py-6">
      <h1 className="text-2xl font-semibold tracking-tight mb-6">{title}</h1>
      <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-8 text-center">
        <div className="text-sm text-zinc-400 mb-1">Coming in {phase}</div>
        <div className="text-xs text-zinc-600">
          This screen is scaffolded but not yet implemented.
        </div>
      </div>
    </div>
  );
}

export const PresetsStub = () => <Stub title="Presets" phase="Phase 4" />;
export const SettingsStub = () => <Stub title="Settings" phase="Phase 5" />;

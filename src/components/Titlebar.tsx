import { useEffect, useState } from "react";
import { Minus, X } from "lucide-react";
import { cn } from "../lib/cn";
import { isDesktop, windowControls } from "../lib/window";
import LogoMark from "./LogoMark";
import { usePlaying } from "./PlayingProvider";
import { formatClock } from "../lib/format";

interface ControlProps {
  label: string;
  onClick: () => void;
  danger?: boolean;
  children: ReactNode;
}

function Control({ label, onClick, danger = false, children }: ControlProps) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      disabled={!isDesktop}
      onClick={onClick}
      className={cn(
        "grid h-full w-11 place-items-center border-l border-white/[0.06] text-hud-muted transition-colors disabled:opacity-30",
        danger ? "hover:bg-red-500/20 hover:text-red-400" : "hover:bg-white/[0.06] hover:text-[color:var(--accent-strong)]"
      )}
    >
      {children}
    </button>
  );
}

export default function Titlebar() {
  const [maximized, setMaximized] = useState(false);
  const playing = usePlaying();

  useEffect(() => {
    // No longer tracking minimize-to-tray state
  }, []);

  return (
    <header className="titlebar-grip relative z-20 flex h-11 shrink-0 select-none border-b border-white/[0.07] bg-[#0b0a0f]/70 pl-4 backdrop-blur-xl">
      <div className="flex items-center gap-2.5">
        <LogoMark className="h-6 w-6 drop-shadow-[0_0_8px_rgba(253,199,83,0.4)]" />
        <span className="font-display text-[13px] tracking-[0.26em] text-white">SMOZ</span>
        <span className="font-hud text-[10px] uppercase tracking-[0.34em] text-[color:var(--accent-soft)]">
          Launcher
        </span>
      </div>

      <div data-tauri-drag-region className="h-full flex-1" />

      <div
        data-tauri-drag-region
        className="hidden h-full items-center gap-2.5 pr-6 font-hud text-[10px] uppercase tracking-[0.26em] sm:flex"
      >
        {playing ? (
          <>
            <span className="status-pulse h-1.5 w-1.5 rounded-full bg-[color-panel]/50 border-2 border-[color:var(--accent-soft)]" />
            <span className="text-hud-muted">System online</span>
            <span className="font-mono tracking-normal text-[color:var(--accent-soft)]">
              {formatClock(playing.elapsedSeconds)}
            </span>
          </>
        ) : (
          <>
            <span className="status-pulse h-1.5 w-1.5 rounded-full bg-[color-panel]/50 border-2 border-[color:var(--accent-soft)]" />
            <span className="text-hud-muted">System online</span>
            <span className="text-white/15">/</span>
            <span className="text-hud-muted">v0.1.0</span>
          </>
        )}
      </div>

      <div className="flex h-full items-stretch">
        <Control label="Minimize" onClick={() => void windowControls.minimize()}>
          <Minus size={14} strokeWidth={1.6} />
        </Control>
        <Control
          onClick={() => void windowControls.toggleMaximize()}
        >
          <X size={13} strokeWidth={1.6} />
        </Control>
        <Control label="Close" danger onClick={() => void windowControls.close()}>
          <X size={14} strokeWidth={1.6} />
        </Control>
      </div>
    </header>
  );
}
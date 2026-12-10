import { useEffect, useState, type ReactNode } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { Maximize2, Minimize2, Minus, X } from "lucide-react";
import { cn } from "../lib/cn";
import { version as fallbackVersion } from "../../package.json";
import { isDesktop, windowControls } from "../lib/window";
import LogoMark from "./LogoMark";
import { usePlaying } from "./PlayingProvider";
import { formatClock } from "../lib/format";
import type { ChromePhase } from "../lib/chrome";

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
        "grid h-full w-11 place-items-center border-l border-[color:var(--border-gold)] text-hud-muted transition-colors disabled:opacity-30",
        danger
          ? "hover:bg-red-500/20 hover:text-red-400"
          : "hover:bg-white/[0.06] hover:text-[color:var(--accent-strong)]",
      )}
    >
      {children}
    </button>
  );
}

export default function Titlebar({ phase }: { phase: ChromePhase }) {
  const [maximized, setMaximized] = useState(false);
  const [version, setVersion] = useState(fallbackVersion);
  const playing = usePlaying();
  const preloading = phase === "loading";

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void windowControls.isMaximized().then(setMaximized);
    void windowControls
      .onResized(() => {
        void windowControls.isMaximized().then(setMaximized);
      })
      .then((off) => {
        unlisten = off;
      });
    return () => unlisten?.();
  }, []);

  useEffect(() => {
    let cancelled = false;
    void getVersion()
      .then((value) => {
        if (!cancelled) setVersion(value);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <header
      className={cn(
        "titlebar-grip relative z-40 flex h-11 shrink-0 select-none pl-4",
        preloading
          ? "border-b border-transparent bg-transparent"
          : "border-b border-[color:var(--border-gold)] bg-deep/80 backdrop-blur-xl",
        phase === "exiting" && "titlebar-enter",
      )}
    >
      {!preloading && (
        <div className="chrome-brand flex items-center gap-2.5">
          <LogoMark className="h-6 w-6 drop-shadow-[0_0_8px_rgba(255,212,121,0.4)]" />
          <span className="font-display text-[13px] tracking-[0.26em] text-white">SMOZ</span>
          <span className="font-hud text-[12px] uppercase tracking-[0.34em] text-[color:var(--accent-soft)]">
            Launcher
          </span>
        </div>
      )}

      <div data-tauri-drag-region className="h-full flex-1" />

      {!preloading && (
        <div
          data-tauri-drag-region
          className="chrome-status hidden h-full items-center gap-2.5 pr-6 font-hud text-[12px] uppercase tracking-[0.26em] sm:flex"
        >
          {playing.isPlaying ? (
            <>
              <span className="status-pulse h-1.5 w-1.5 rounded-full border-2 border-[color:var(--accent-soft)] bg-panel/50" />
              <span className="text-[color:var(--accent-soft)]">
                {playing.gameName ?? "Playing"}
              </span>
              <span className="font-mono tracking-normal text-white/80">
                {formatClock(playing.elapsedSeconds)}
              </span>
            </>
          ) : (
            <>
              <span className="status-pulse h-1.5 w-1.5 rounded-full border-2 border-[color:var(--accent-soft)] bg-panel/50" />
              <span className="text-hud-muted">System online</span>
              <span className="text-white/15">/</span>
              <span className="text-hud-muted">v{version}</span>
            </>
          )}
        </div>
      )}

      <div className="flex h-full items-stretch">
        <Control label="Minimize" onClick={() => void windowControls.minimize()}>
          <Minus size={14} strokeWidth={1.6} />
        </Control>
        <Control
          label={maximized ? "Restore" : "Maximize"}
          onClick={() => void windowControls.toggleMaximize()}
        >
          {maximized ? <Minimize2 size={13} strokeWidth={1.6} /> : <Maximize2 size={12} strokeWidth={1.6} />}
        </Control>
        <Control label="Close" danger onClick={() => void windowControls.close()}>
          <X size={14} strokeWidth={1.6} />
        </Control>
      </div>
    </header>
  );
}

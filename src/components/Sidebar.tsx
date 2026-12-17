import { useEffect, useState } from "react";
import { NavLink } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import {
  BarChart3,
  Briefcase,
  Clapperboard,
  Cpu,
  Film,
  Library,
  Mic2,
  Power,
  Settings,
  ShieldCheck,
  Zap,
} from "lucide-react";
import { cn } from "../lib/cn";
import { isDesktop } from "../lib/window";
import { version as fallbackVersion } from "../../package.json";
import BoostModal from "./BoostModal";
import VirusScanModal from "./VirusScanModal";

const links = [
  { to: "/library", label: "Library", icon: Library },
  { to: "/apps", label: "Apps", icon: Briefcase },
  { to: "/stats", label: "Stats", icon: BarChart3 },
  { to: "/captures", label: "Captures", icon: Clapperboard },
  { to: "/clips", label: "Clips", icon: Film },
  { to: "/gpu", label: "GPU", icon: Cpu },
  { to: "/voice", label: "Voice", icon: Mic2 },
  { to: "/settings", label: "Settings", icon: Settings },
];

export default function Sidebar({ entering = false }: { entering?: boolean }) {
  const [version, setVersion] = useState(fallbackVersion);
  const [dialog, setDialog] = useState<"virus" | "boost" | null>(null);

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
    <nav
      className={cn(
        "flex h-full min-h-0 w-[172px] shrink-0 flex-col border-r border-[color:var(--border-gold)] bg-deep/50 backdrop-blur-xl",
        entering && "sidebar-enter",
      )}
    >
      <div className="min-h-0 flex-1 overflow-y-auto p-3">
        <p
          className="sidebar-item mb-2 px-2 font-hud text-[12px] uppercase tracking-[0.32em] text-[color:var(--accent-soft)]/60"
          style={entering ? { animationDelay: "40ms" } : undefined}
        >
          Navigation
        </p>
        {links.map(({ to, label, icon: Icon }, index) => (
          <NavLink
            key={to}
            to={to}
            className={({ isActive }) =>
              cn(
                "sidebar-item flex items-center gap-2.5 rounded-[8px] border px-2.5 py-2 font-hud text-[12px] uppercase tracking-[0.18em] transition-colors",
                isActive
                  ? "border-[color:var(--accent-soft)]/40 bg-[color:var(--accent-soft)]/10 text-[color:var(--accent-soft)]"
                  : "border-transparent text-hud-muted hover:border-[color:var(--border-gold)] hover:bg-white/[0.04] hover:text-white",
              )
            }
            style={entering ? { animationDelay: `${110 + index * 70}ms` } : undefined}
          >
            <Icon size={15} strokeWidth={1.6} />
            {label}
          </NavLink>
        ))}
      </div>

      <div className="shrink-0 space-y-1.5 px-3 pb-2">
        <button
          type="button"
          aria-label="Virus Scan"
          title="Scan for malware"
          disabled={!isDesktop}
          onClick={() => setDialog("virus")}
          className="flex h-8 w-full items-center gap-2 rounded border border-[color:var(--border-gold)] bg-white/[0.02] px-2.5 font-hud text-[10px] uppercase tracking-[0.14em] text-[color:var(--accent-soft)]/85 transition hover:border-[color:var(--accent-soft)]/50 hover:bg-[color:var(--accent-soft)]/10 hover:text-[color:var(--accent-soft)] hover:shadow-[0_0_16px_rgba(255,212,121,0.22)] disabled:cursor-not-allowed disabled:opacity-30"
        >
          <ShieldCheck size={14} strokeWidth={1.8} />
          Virus Scan
        </button>
        <button
          type="button"
          aria-label="Boost"
          title="Free up memory and disk space"
          disabled={!isDesktop}
          onClick={() => setDialog("boost")}
          className="flex h-8 w-full items-center gap-2 rounded border border-[color:var(--border-gold)] bg-white/[0.02] px-2.5 font-hud text-[10px] uppercase tracking-[0.14em] text-[color:var(--accent-soft)]/85 transition hover:border-[color:var(--accent-soft)]/50 hover:bg-[color:var(--accent-soft)]/10 hover:text-[color:var(--accent-soft)] hover:shadow-[0_0_16px_rgba(255,212,121,0.22)] disabled:cursor-not-allowed disabled:opacity-30"
        >
          <Zap size={14} strokeWidth={1.8} />
          Boost
        </button>
      </div>

      <div className="flex shrink-0 items-center justify-between px-5 pb-4 pt-1">
        <p
          className="sidebar-item font-hud text-[12px] uppercase tracking-[0.24em] text-hud-muted/60"
          style={entering ? { animationDelay: "420ms" } : undefined}
        >
          v{version}
        </p>
        <button
          type="button"
          aria-label="End Launcher"
          title="End Launcher"
          disabled={!isDesktop}
          onClick={() => {
            void invoke("end_launcher").catch((error: unknown) => {
              console.error("Failed to end launcher:", error);
            });
          }}
          className="flex h-7 items-center gap-1.5 rounded border border-red-500/30 px-2 font-hud text-[10px] uppercase tracking-[0.12em] text-red-400/80 transition hover:border-red-400/60 hover:bg-red-500/15 hover:text-red-300 hover:shadow-[0_0_14px_rgba(229,56,79,0.28)] disabled:cursor-not-allowed disabled:opacity-30"
        >
          <Power size={14} strokeWidth={1.8} />
          END
        </button>
      </div>

      {dialog === "virus" && <VirusScanModal onClose={() => setDialog(null)} />}
      {dialog === "boost" && <BoostModal onClose={() => setDialog(null)} />}
    </nav>
  );
}


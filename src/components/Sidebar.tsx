import { useEffect, useState } from "react";
import { NavLink } from "react-router-dom";
import { getVersion } from "@tauri-apps/api/app";
import { BarChart3, Briefcase, Clapperboard, Cpu, Film, Library, Settings } from "lucide-react";
import { cn } from "../lib/cn";
import { version as fallbackVersion } from "../../package.json";

const links = [
  { to: "/library", label: "Library", icon: Library },
  { to: "/apps", label: "Apps", icon: Briefcase },
  { to: "/stats", label: "Stats", icon: BarChart3 },
  { to: "/captures", label: "Captures", icon: Clapperboard },
  { to: "/clips", label: "Clips", icon: Film },
  { to: "/gpu", label: "GPU", icon: Cpu },
  { to: "/settings", label: "Settings", icon: Settings },
];

export default function Sidebar({ entering = false }: { entering?: boolean }) {
  const [version, setVersion] = useState(fallbackVersion);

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

      <div className="shrink-0 px-5 pb-4 pt-1">
        <p
          className="sidebar-item font-hud text-[12px] uppercase tracking-[0.24em] text-hud-muted/60"
          style={entering ? { animationDelay: "420ms" } : undefined}
        >
          v{version}
        </p>
      </div>
    </nav>
  );
}


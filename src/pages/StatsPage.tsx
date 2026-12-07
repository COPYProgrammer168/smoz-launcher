import { useState } from "react";
import { cn } from "../lib/cn";

export default function StatsPage() {
  const [stats, setStats] = useState({
    totalPlaytime: "00:00:00",
    coreStatus: "NOMINAL",
  });

  return (
    <div className="p-6 bg-[color-panel] rounded-2xl border border-[color-panel]/60 shadow-lg">
      <div className="grid grid-cols-2 gap-6">
        <div>
          <p className="font-hud text-[10px] uppercase tracking-[0.3em] text-[color:var(--accent-soft)]">
            Total Playtime
          </p>
          <p className="font-display text-2xl font-semibold text-[color:var(--accent-soft)]">
            {stats.totalPlaytime}
          </p>
        </div>
        <div>
          <p className="font-hud text-[10px] uppercase tracking-[0.3em] text-[color:var(--accent-soft)]">
            Core Status
          </p>
          <div className="w-6 h-6 rounded-full bg-[color-panel]/50 border-2 border-[color-panel]/60 flex items-center justify-center">
            <span className="text-[color:var(--accent-warm)]">●</span>
          </div>
        </div>
      </div>
    </div>
  );
}
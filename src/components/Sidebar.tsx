import { useState } from "react";

export default function Sidebar() {
  const [selected, setSelected] = useState<"library" | "stats" | "collections" | "settings">("library");

  return (
    <nav className="space-y-2 p-2 bg-[color-panel]/80 backdrop-blur-xl rounded-2xl border border-[color-panel]/60">
      <button
        onClick={() => setSelected("library")}
        className="flex items-center gap-3 rounded-md p-2 border-2 border-transparent transition-colors hover:border-[color-void]/50 hover:bg-[color-panel]/30"
      >
        <span className="text-[10px] font-medium text-[color:var(--accent-soft)]">LIBRARY</span>
      </button>
      <button
        onClick={() => setSelected("stats")}
        className="flex items-center gap-3 rounded-md p-2 border-2 border-transparent transition-colors hover:border-[color-void]/50 hover:bg-[color-panel]/30"
      >
        <span className="text-[10px] font-medium text-[color:var(--accent-soft)]">STATS</span>
      </button>
      <button
        onClick={() => setSelected("collections")}
        className="flex items-center gap-3 rounded-md p-2 border-2 border-transparent transition-colors hover:border-[color-void]/50 hover:bg-[color-panel]/30"
      >
        <span className="text-[10px] font-medium text-[color:var(--accent-soft)]">COLLECTIONS</span>
      </button>
      <button
        onClick={() => setSelected("settings")}
        className="flex items-center gap-3 rounded-md p-2 border-2 border-transparent transition-colors hover:border-[color-void]/50 hover:bg-[color-panel]/30"
      >
        <span className="text-[10px] font-medium text-[color:var(--accent-soft)]">SETTINGS</span>
      </button>
    </nav>
  );
}